#![allow(dead_code)]
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Deletes leftover LibreHardwareMonitorLib.dll from v1.3.0 next to the exe (PR #2 by misutesu-desu).
pub fn delete_stale_libraries() {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let stale = dir.join("LibreHardwareMonitorLib.dll");
            if stale.exists() {
                let _ = fs::remove_file(stale);
            }
        }
    }
}

/// Checks if PawnIO driver is installed on Windows (PR #2 by misutesu-desu).
pub fn is_pawnio_installed() -> bool {
    #[cfg(windows)]
    {
        use winreg::enums::HKEY_LOCAL_MACHINE;
        use winreg::RegKey;
        let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
        hklm.open_subkey(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\PawnIO")
            .is_ok()
            || hklm
                .open_subkey(r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\PawnIO")
                .is_ok()
            || Path::new(r"C:\Program Files\PawnIO\PawnIO.sys").exists()
    }
    #[cfg(not(windows))]
    {
        true // Linux uses native kernel hwmon/rapl, does not need PawnIO
    }
}

/// Downloads and installs the official signed PawnIO driver directly inside PulseGlass (Windows).
pub fn install_pawnio_driver(en: bool) -> Result<String, String> {
    #[cfg(windows)]
    {
        use std::io::Read;
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const PAWNIO_URL: &str =
            "https://github.com/namazso/PawnIO.Setup/releases/latest/download/PawnIO_setup.exe";

        let tls = ureq::native_tls::TlsConnector::new()
            .map_err(|e| format!("TLS error: {}", e))?;
        let agent = ureq::AgentBuilder::new()
            .tls_connector(std::sync::Arc::new(tls))
            .build();

        let resp = agent
            .get(PAWNIO_URL)
            .set("User-Agent", &format!("babbs/{}", APP_VERSION))
            .timeout(std::time::Duration::from_secs(45))
            .call()
            .map_err(|e| {
                if en {
                    format!("PawnIO download failed: {}", e)
                } else {
                    format!("PawnIO indirilemedi: {}", e)
                }
            })?;

        let tmp_exe = std::env::temp_dir().join("PawnIO_setup_babbs.exe");
        {
            let mut reader = resp.into_reader();
            let mut out = fs::File::create(&tmp_exe).map_err(|e| e.to_string())?;
            std::io::copy(&mut reader, &mut out).map_err(|e| e.to_string())?;
        }

        // Validate PE 'MZ' header
        let mut magic = [0u8; 2];
        let valid = fs::File::open(&tmp_exe)
            .and_then(|mut f| f.read_exact(&mut magic))
            .is_ok()
            && magic == [b'M', b'Z'];
        if !valid {
            let _ = fs::remove_file(&tmp_exe);
            return Err(if en {
                "Downloaded PawnIO installer is invalid.".to_string()
            } else {
                "İndirilen PawnIO kurulum dosyası geçersiz.".to_string()
            });
        }

        let status = Command::new(&tmp_exe)
            .args(["-install", "-silent"])
            .creation_flags(CREATE_NO_WINDOW)
            .status()
            .map_err(|e| e.to_string())?;
        let _ = fs::remove_file(&tmp_exe);

        if status.success() || is_pawnio_installed() {
            Ok(if en {
                "PawnIO driver installed! Hardware CPU Wattage & Core Temp active.".to_string()
            } else {
                "PawnIO sürücüsü kuruldu! Donanımsal CPU Watt ve çekirdek sıcaklığı aktif."
                    .to_string()
            })
        } else {
            Err(if en {
                format!("PawnIO installer exited with code {:?}.", status.code())
            } else {
                format!("PawnIO kurulumu hata koduyla sonlandı: {:?}.", status.code())
            })
        }
    }
    #[cfg(not(windows))]
    {
        Ok(if en {
            "Linux uses native kernel sensors (PawnIO is Windows-only).".to_string()
        } else {
            "Linux çekirdek sensörlerini doğrudan kullanır (PawnIO yalnızca Windows içindir)."
                .to_string()
        })
    }
}

/// Opens a URL without inheriting elevated Admin privileges on Windows (PR #2 by misutesu-desu).
pub fn open_url_non_elevated(url: &str) {
    #[cfg(windows)]
    {
        let _ = Command::new("explorer.exe").arg(url).spawn();
    }
    #[cfg(target_os = "linux")]
    {
        let _ = Command::new("xdg-open").arg(url).spawn();
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = url;
    }
}

/// Opens the folder containing a given executable path and highlights the file.
pub fn open_file_location(path: &str) {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return;
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // Strip extended-length prefix \\?\ if present and normalize slashes
        let clean = trimmed
            .strip_prefix(r"\\?\")
            .unwrap_or(trimmed)
            .replace('/', "\\");
        let p = Path::new(&clean);
        if p.exists() {
            // CRITICAL: Use raw_arg so Rust does NOT double-escape quotes inside /select,"..."
            // (escaped quotes cause explorer.exe to silently fall back to Documents/Belgeler!)
            let _ = Command::new("explorer.exe")
                .raw_arg(format!("/select,\"{}\"", clean))
                .spawn();
        } else if let Some(parent) = p.parent() {
            if parent.exists() {
                let _ = Command::new("explorer.exe").arg(parent).spawn();
            }
        }
    }
    #[cfg(target_os = "linux")]
    {
        if let Some(parent) = Path::new(trimmed).parent() {
            let _ = Command::new("xdg-open").arg(parent).spawn();
        }
    }
}

pub fn is_system_installed() -> bool {
    #[cfg(windows)]
    {
        use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
        use winreg::RegKey;
        for sub in [
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\babbs",
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\PulseGlass",
        ] {
            if RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey(sub).is_ok()
                || RegKey::predef(HKEY_CURRENT_USER).open_subkey(sub).is_ok()
            {
                return true;
            }
        }
        false
    }
    #[cfg(target_os = "linux")]
    {
        let apps = dirs::data_local_dir()
            .unwrap_or_else(|| PathBuf::from(".local/share"))
            .join("applications");
        apps.join("babbs.desktop").exists() || apps.join("pulseglass.desktop").exists()
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        false
    }
}

pub fn is_autostart_enabled() -> bool {
    #[cfg(windows)]
    {
        use winreg::enums::HKEY_CURRENT_USER;
        use winreg::RegKey;
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        if let Ok(key) = hkcu.open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Run") {
            let v1: Result<String, _> = key.get_value("babbs");
            let v2: Result<String, _> = key.get_value("PulseGlass");
            return v1.is_ok() || v2.is_ok();
        }
        false
    }
    #[cfg(target_os = "linux")]
    {
        let dir = dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from(".config"))
            .join("autostart");
        dir.join("babbs.desktop").exists() || dir.join("pulseglass.desktop").exists()
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        false
    }
}

pub fn set_autostart(enabled: bool) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    set_autostart_for_exe(&exe, enabled)
}

pub fn set_autostart_for_exe(exe: &Path, enabled: bool) -> Result<(), String> {
    #[cfg(windows)]
    {
        use winreg::enums::{HKEY_CURRENT_USER, KEY_WRITE};
        use winreg::RegKey;
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let key = hkcu
            .open_subkey_with_flags(r"Software\Microsoft\Windows\CurrentVersion\Run", KEY_WRITE)
            .map_err(|e| e.to_string())?;
        if enabled {
            let _ = key.delete_value("PulseGlass");
            let _ = key.delete_value("PulseGlassWidget");
            key.set_value("babbs", &format!("\"{}\"", exe.display()))
                .map_err(|e| e.to_string())?;
        } else {
            let _ = key.delete_value("babbs");
            let _ = key.delete_value("PulseGlass");
            let _ = key.delete_value("PulseGlassWidget");
        }
        Ok(())
    }
    #[cfg(target_os = "linux")]
    {
        let dir = dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from(".config"))
            .join("autostart");
        let file = dir.join("babbs.desktop");
        let legacy = dir.join("pulseglass.desktop");
        let _ = fs::remove_file(&legacy);
        if enabled {
            fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            let content = format!(
                "[Desktop Entry]\nType=Application\nName=babbs\nExec=\"{}\"\nIcon=babbs\nX-GNOME-Autostart-enabled=true\n",
                exe.display()
            );
            fs::write(&file, content).map_err(|e| e.to_string())?;
        } else if file.exists() {
            let _ = fs::remove_file(&file);
        }
        Ok(())
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = (enabled, exe);
        Ok(())
    }
}

/// Checks whether a running executable path belongs to a legacy system-installed `PulseGlass` folder
/// (never touches portable copies in Downloads/Desktop).
pub fn is_legacy_pulseglass_install_path(exe: &Path) -> bool {
    let Some(parent) = exe.parent() else {
        return false;
    };
    let parent_name = parent
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or_default();
    let exe_name = exe
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or_default();
    if cfg!(windows) {
        if !parent_name.eq_ignore_ascii_case("PulseGlass") {
            return false;
        }
        let full_l = parent.to_string_lossy().to_ascii_lowercase();
        full_l.contains(r"\program files\pulseglass")
            || full_l.contains(r"\program files (x86)\pulseglass")
            || full_l.contains(r"\programs\pulseglass")
    } else {
        exe_name.eq_ignore_ascii_case("pulseglass")
            && parent.to_string_lossy().ends_with("/.local/bin")
    }
}

/// Automatically migrates a legacy `PulseGlass` system installation (folder, exe name, Windows Apps
/// registry entry, Start Menu & Desktop shortcuts, and Autostart) to `babbs` when launched after an
/// in-app update. Also keeps `DisplayVersion` in Windows Apps synced on normal `babbs` updates.
///
/// Returns `true` if a relaunch into the new `babbs` executable was scheduled (caller should exit).
pub fn migrate_legacy_install_or_sync() -> bool {
    let Ok(current_exe) = std::env::current_exe() else {
        return false;
    };

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_WRITE};
        use winreg::RegKey;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;

        // Case 1: Currently running inside legacy `...\PulseGlass\PulseGlass.exe` after an in-app update
        if is_legacy_pulseglass_install_path(&current_exe) {
            let had_desktop_lnk = dirs::desktop_dir()
                .map(|d| d.join("PulseGlass.lnk").exists())
                .unwrap_or(false);
            let had_autostart = is_autostart_enabled();

            if install_windows(&current_exe, had_desktop_lnk, false).is_ok() {
                let admin = is_process_elevated();
                let target_exe = if admin {
                    PathBuf::from(r"C:\Program Files\babbs\babbs.exe")
                } else {
                    dirs::data_local_dir()
                        .unwrap_or_else(|| PathBuf::from("."))
                        .join("Programs")
                        .join("babbs")
                        .join("babbs.exe")
                };
                if target_exe.exists()
                    && target_exe.canonicalize().ok() != current_exe.canonicalize().ok()
                {
                    if had_autostart {
                        let _ = set_autostart_for_exe(&target_exe, true);
                    }
                    if let Some(old_dir) = current_exe.parent() {
                        let cmd_path = std::env::temp_dir().join("babbs_migrate_cleanup.cmd");
                        let script = format!(
                            "@echo off\r\ntimeout /t 2 /nobreak >nul\r\nstart \"\" \"{}\"\r\ntimeout /t 1 /nobreak >nul\r\nrmdir /s /q \"{}\"\r\ndel \"%~f0\"\r\n",
                            target_exe.display(),
                            old_dir.display()
                        );
                        if fs::write(&cmd_path, script).is_ok()
                            && Command::new("cmd.exe")
                                .args(["/C", &cmd_path.display().to_string()])
                                .creation_flags(CREATE_NO_WINDOW)
                                .spawn()
                                .is_ok()
                        {
                            return true;
                        }
                    }
                }
            }
            return false;
        }

        // Case 2: Already running as `babbs.exe` — keep Windows Installed Apps `DisplayVersion` synced
        // after in-app updates, and clean up any leftover legacy `PulseGlass` registry/shortcut entries!
        for root in [
            RegKey::predef(HKEY_LOCAL_MACHINE),
            RegKey::predef(HKEY_CURRENT_USER),
        ] {
            if let Ok(key) = root.open_subkey_with_flags(
                r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\babbs",
                KEY_WRITE,
            ) {
                let cur_ver: String = key.get_value("DisplayVersion").unwrap_or_default();
                if cur_ver != APP_VERSION {
                    let _ = key.set_value("DisplayVersion", &APP_VERSION);
                }
                let cur_name: String = key.get_value("DisplayName").unwrap_or_default();
                if cur_name != "babbs" {
                    let _ = key.set_value("DisplayName", &"babbs");
                }
                let _ = root.delete_subkey_all(
                    r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\PulseGlass",
                );
            }
        }
        false
    }

    #[cfg(target_os = "linux")]
    {
        if is_legacy_pulseglass_install_path(&current_exe) {
            let had_autostart = is_autostart_enabled();
            if install_linux(&current_exe, false).is_ok() {
                let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("."));
                let target_bin = home.join(".local/bin/babbs");
                if target_bin.exists() {
                    if had_autostart {
                        let _ = set_autostart_for_exe(&target_bin, true);
                    }
                    let _ = fs::remove_file(&current_exe);
                    let _ = fs::remove_file(home.join(".local/share/applications/pulseglass.desktop"));
                    let _ = fs::remove_file(home.join(".local/share/icons/hicolor/256x256/apps/pulseglass.png"));
                    if Command::new(&target_bin).spawn().is_ok() {
                        return true;
                    }
                }
            }
        }
        false
    }

    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = current_exe;
        false
    }
}

/// Installs a source binary (or the current executable) into the OS Apps list + Start Menu / Desktop.
pub fn install_binary_to_system(
    source_exe: &Path,
    create_desktop_shortcut: bool,
    en: bool,
) -> Result<String, String> {
    #[cfg(windows)]
    {
        install_windows(source_exe, create_desktop_shortcut, en)
    }
    #[cfg(target_os = "linux")]
    {
        let _ = create_desktop_shortcut;
        install_linux(source_exe, en)
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = (source_exe, create_desktop_shortcut, en);
        Err("Unsupported OS".to_string())
    }
}

pub fn install_current_to_system(create_desktop_shortcut: bool, en: bool) -> Result<String, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    install_binary_to_system(&exe, create_desktop_shortcut, en)
}

pub fn uninstall_from_system(en: bool) -> Result<String, String> {
    #[cfg(windows)]
    {
        uninstall_windows(en)
    }
    #[cfg(target_os = "linux")]
    {
        uninstall_linux(en)
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = en;
        Err("Unsupported OS".to_string())
    }
}

#[cfg(windows)]
fn is_process_elevated() -> bool {
    use winreg::enums::{HKEY_LOCAL_MACHINE, KEY_WRITE};
    use winreg::RegKey;
    RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey_with_flags(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall", KEY_WRITE)
        .is_ok()
}

#[cfg(windows)]
fn create_windows_shortcut(lnk_path: &Path, target: &Path, workdir: &Path) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let ps = format!(
        "$ws = New-Object -ComObject WScript.Shell; $s = $ws.CreateShortcut('{}'); $s.TargetPath = '{}'; $s.WorkingDirectory = '{}'; $s.IconLocation = '{},0'; $s.Description = 'babbs'; $s.Save()",
        lnk_path.display().to_string().replace('\'', "''"),
        target.display().to_string().replace('\'', "''"),
        workdir.display().to_string().replace('\'', "''"),
        target.display().to_string().replace('\'', "''"),
    );
    let _ = Command::new("powershell")
        .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &ps])
        .creation_flags(CREATE_NO_WINDOW)
        .status();
}

#[cfg(windows)]
fn install_windows(source_exe: &Path, create_desktop: bool, en: bool) -> Result<String, String> {
    use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
    use winreg::RegKey;

    let admin = is_process_elevated();
    let install_dir = if admin {
        PathBuf::from(r"C:\Program Files\babbs")
    } else {
        dirs::data_local_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("Programs")
            .join("babbs")
    };

    fs::create_dir_all(&install_dir).map_err(|e| format!("Dir error: {}", e))?;
    let target_exe = install_dir.join("babbs.exe");

    if source_exe.canonicalize().ok() != target_exe.canonicalize().ok() {
        fs::copy(source_exe, &target_exe).map_err(|e| format!("Copy error: {}", e))?;
    }

    let size_kb = fs::metadata(&target_exe)
        .map(|m| (m.len() / 1024).max(1) as u32)
        .unwrap_or(5000);

    // Register in Windows Installed Apps (Ayarlar -> Uygulamalar) and clean legacy PulseGlass entry
    let root = if admin {
        RegKey::predef(HKEY_LOCAL_MACHINE)
    } else {
        RegKey::predef(HKEY_CURRENT_USER)
    };
    let _ = root.delete_subkey_all(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\PulseGlass");
    let (key, _) = root
        .create_subkey(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\babbs")
        .map_err(|e| format!("Registry error: {}", e))?;

    let exe_str = target_exe.display().to_string();
    let dir_str = install_dir.display().to_string();
    let _ = key.set_value("DisplayName", &"babbs");
    let _ = key.set_value("DisplayVersion", &APP_VERSION);
    let _ = key.set_value("Publisher", &"yafermys");
    let _ = key.set_value("DisplayIcon", &format!("{},0", exe_str));
    let _ = key.set_value("InstallLocation", &dir_str);
    let _ = key.set_value("UninstallString", &format!("\"{}\" --uninstall", exe_str));
    let _ = key.set_value("QuietUninstallString", &format!("\"{}\" --uninstall", exe_str));
    let _ = key.set_value("URLInfoAbout", &"https://github.com/yafermys/babbs");
    let _ = key.set_value("EstimatedSize", &size_kb);
    let _ = key.set_value("NoModify", &1u32);
    let _ = key.set_value("NoRepair", &1u32);

    // Start Menu shortcut (and clean legacy PulseGlass shortcut if present)
    let start_menu = if admin {
        PathBuf::from(r"C:\ProgramData\Microsoft\Windows\Start Menu\Programs")
    } else {
        dirs::data_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join(r"Microsoft\Windows\Start Menu\Programs")
    };
    let _ = fs::create_dir_all(&start_menu);
    let _ = fs::remove_file(start_menu.join("PulseGlass.lnk"));
    create_windows_shortcut(&start_menu.join("babbs.lnk"), &target_exe, &install_dir);

    if create_desktop {
        if let Some(desktop) = dirs::desktop_dir() {
            let _ = fs::remove_file(desktop.join("PulseGlass.lnk"));
            create_windows_shortcut(&desktop.join("babbs.lnk"), &target_exe, &install_dir);
        }
    }

    // Notify Windows Shell so Explorer / Start Menu / Desktop refresh the embedded app icon immediately
    unsafe {
        use windows_sys::Win32::UI::Shell::{SHChangeNotify, SHCNE_ASSOCCHANGED, SHCNF_IDLIST};
        SHChangeNotify(SHCNE_ASSOCCHANGED as i32, SHCNF_IDLIST, std::ptr::null(), std::ptr::null());
    }

    Ok(if en {
        format!(
            "Installed to {} and registered in Windows Installed Apps & Start Menu.",
            install_dir.display()
        )
    } else {
        format!(
            "{} konumuna kuruldu, Windows Uygulamalar listesine ve Başlat menüsüne eklendi.",
            install_dir.display()
        )
    })
}

#[cfg(windows)]
fn uninstall_windows(en: bool) -> Result<String, String> {
    use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
    use winreg::RegKey;

    let mut install_dir: Option<PathBuf> = None;

    for root in [
        RegKey::predef(HKEY_LOCAL_MACHINE),
        RegKey::predef(HKEY_CURRENT_USER),
    ] {
        for sub in [
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\babbs",
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\PulseGlass",
        ] {
            if let Ok(key) = root.open_subkey(sub) {
                if let Ok(loc) = key.get_value::<String, _>("InstallLocation") {
                    install_dir = Some(PathBuf::from(loc));
                }
            }
            let _ = root.delete_subkey_all(sub);
        }
    }

    let _ = set_autostart(false);

    // Remove Start Menu & Desktop shortcuts (both babbs & legacy PulseGlass)
    let candidates = [
        PathBuf::from(r"C:\ProgramData\Microsoft\Windows\Start Menu\Programs\babbs.lnk"),
        PathBuf::from(r"C:\ProgramData\Microsoft\Windows\Start Menu\Programs\PulseGlass.lnk"),
        dirs::data_dir()
            .unwrap_or_default()
            .join(r"Microsoft\Windows\Start Menu\Programs\babbs.lnk"),
        dirs::data_dir()
            .unwrap_or_default()
            .join(r"Microsoft\Windows\Start Menu\Programs\PulseGlass.lnk"),
        dirs::desktop_dir().unwrap_or_default().join("babbs.lnk"),
        dirs::desktop_dir().unwrap_or_default().join("PulseGlass.lnk"),
    ];
    for c in &candidates {
        if c.exists() {
            let _ = fs::remove_file(c);
        }
    }

    // Schedule folder cleanup after process exits (safe even when uninstalling itself)
    if let Some(dir) = install_dir {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let cmd_path = std::env::temp_dir().join("babbs_uninstall.cmd");
        let script = format!(
            "@echo off\r\ntimeout /t 2 /nobreak >nul\r\nrmdir /s /q \"{}\"\r\ndel \"%~f0\"\r\n",
            dir.display()
        );
        if fs::write(&cmd_path, script).is_ok() {
            let _ = Command::new("cmd.exe")
                .args(["/C", &cmd_path.display().to_string()])
                .creation_flags(CREATE_NO_WINDOW)
                .spawn();
        }
    }

    Ok(if en {
        "babbs has been uninstalled from Windows Apps & Start Menu.".to_string()
    } else {
        "babbs, Windows Uygulamalar listesinden ve Başlat menüsünden kaldırıldı.".to_string()
    })
}

#[cfg(target_os = "linux")]
fn install_linux(source_exe: &Path, en: bool) -> Result<String, String> {
    use std::os::unix::fs::PermissionsExt;

    let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("."));
    let bin_dir = home.join(".local/bin");
    let app_dir = home.join(".local/share/applications");
    let icon_dir = home.join(".local/share/icons/hicolor/256x256/apps");

    fs::create_dir_all(&bin_dir).map_err(|e| e.to_string())?;
    fs::create_dir_all(&app_dir).map_err(|e| e.to_string())?;
    fs::create_dir_all(&icon_dir).map_err(|e| e.to_string())?;

    let target_bin = bin_dir.join("babbs");
    if source_exe.canonicalize().ok() != target_bin.canonicalize().ok() {
        fs::copy(source_exe, &target_bin).map_err(|e| e.to_string())?;
        let mut perms = fs::metadata(&target_bin)
            .map_err(|e| e.to_string())?
            .permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&target_bin, perms).map_err(|e| e.to_string())?;
    }

    let icon_bytes = include_bytes!("../Assets/app.png");
    let _ = fs::write(icon_dir.join("babbs.png"), icon_bytes);

    let _ = fs::remove_file(app_dir.join("pulseglass.desktop"));
    let desktop_entry = format!(
        "[Desktop Entry]\nType=Application\nName=babbs\nComment=Lightweight glassmorphic hardware monitor & OSD overlay\nExec=\"{}\"\nIcon=babbs\nCategories=System;Monitor;Utility;\nTerminal=false\n",
        target_bin.display()
    );
    fs::write(app_dir.join("babbs.desktop"), desktop_entry).map_err(|e| e.to_string())?;

    Ok(if en {
        format!(
            "Installed to {} and added desktop menu entry.",
            target_bin.display()
        )
    } else {
        format!(
            "{} konumuna kuruldu ve uygulama menüsüne eklendi.",
            target_bin.display()
        )
    })
}

#[cfg(target_os = "linux")]
fn uninstall_linux(en: bool) -> Result<String, String> {
    let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("."));
    for name in ["babbs", "pulseglass"] {
        let _ = fs::remove_file(home.join(format!(".local/bin/{}", name)));
        let _ = fs::remove_file(home.join(format!(".local/share/applications/{}.desktop", name)));
        let _ = fs::remove_file(home.join(format!(".local/share/icons/hicolor/256x256/apps/{}.png", name)));
    }
    let _ = set_autostart(false);
    Ok(if en {
        "babbs has been uninstalled.".to_string()
    } else {
        "babbs sistemden kaldırıldı.".to_string()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_install_path_detection_is_safe() {
        #[cfg(windows)]
        {
            assert!(is_legacy_pulseglass_install_path(Path::new(
                r"C:\Program Files\PulseGlass\PulseGlass.exe"
            )));
            assert!(is_legacy_pulseglass_install_path(Path::new(
                r"C:\Users\test\AppData\Local\Programs\PulseGlass\PulseGlass.exe"
            )));
            assert!(!is_legacy_pulseglass_install_path(Path::new(
                r"C:\Users\test\Downloads\PulseGlass.exe"
            )));
            assert!(!is_legacy_pulseglass_install_path(Path::new(
                r"C:\Program Files\babbs\babbs.exe"
            )));
        }
        #[cfg(not(windows))]
        {
            assert!(is_legacy_pulseglass_install_path(Path::new(
                "/home/user/.local/bin/pulseglass"
            )));
            assert!(!is_legacy_pulseglass_install_path(Path::new(
                "/home/user/Downloads/pulseglass"
            )));
            assert!(!is_legacy_pulseglass_install_path(Path::new(
                "/home/user/.local/bin/babbs"
            )));
        }
    }
}
