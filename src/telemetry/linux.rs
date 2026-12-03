#![cfg(target_os = "linux")]

use crate::models::{GpuInfo, PhysicalDiskInfo, PowerInfo};
use crate::telemetry::smbios::{
    infer_disk_hardware_spec, infer_disk_vendor_from_model, parse_smbios_table, SmbiosHardwareInfo,
};
use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::Instant;

pub fn read_smbios_hardware() -> SmbiosHardwareInfo {
    let mut info = if let Ok(raw) = fs::read("/sys/firmware/dmi/tables/DMI") {
        parse_smbios_table(&raw)
    } else {
        SmbiosHardwareInfo::default()
    };
    let read_dmi = |name: &str| -> String {
        fs::read_to_string(format!("/sys/devices/virtual/dmi/id/{}", name))
            .unwrap_or_default()
            .trim()
            .to_string()
    };
    if info.system.system_vendor.is_empty() {
        info.system.system_vendor = read_dmi("sys_vendor");
    }
    if info.system.system_model.is_empty() {
        info.system.system_model = read_dmi("product_name");
    }
    if info.system.board_vendor.is_empty() {
        info.system.board_vendor = read_dmi("board_vendor");
    }
    if info.system.board_model.is_empty() {
        info.system.board_model = read_dmi("board_name");
    }
    if info.system.bios_vendor.is_empty() {
        info.system.bios_vendor = read_dmi("bios_vendor");
    }
    if info.system.bios_version.is_empty() {
        info.system.bios_version = read_dmi("bios_version");
    }
    info
}

pub fn query_active_network_hardware(iface: &str) -> (String, u64) {
    if iface.is_empty() {
        return (String::new(), 0);
    }
    let speed = fs::read_to_string(format!("/sys/class/net/{}/speed", iface))
        .ok()
        .and_then(|s| s.trim().parse::<i64>().ok())
        .filter(|&v| v > 0)
        .map(|v| v as u64)
        .unwrap_or(0);
    let driver = fs::read_link(format!("/sys/class/net/{}/device/driver", iface))
        .ok()
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string()))
        .unwrap_or_default();
    let model = if !driver.is_empty() {
        format!("{} ({})", iface, driver)
    } else {
        iface.to_string()
    };
    (model, speed)
}

pub struct LinuxIoReader {
    last_disk: HashMap<String, (u64, u64)>,
    last_vm_pages: Option<u64>,
    last_time: Instant,
}

impl LinuxIoReader {
    pub fn new() -> Self {
        Self {
            last_disk: read_proc_diskstats(),
            last_vm_pages: read_vm_pages(),
            last_time: Instant::now(),
        }
    }

    pub fn poll(&mut self) -> (f32, f32, HashMap<String, (f32, f32)>, f32) {
        let now = Instant::now();
        let dt = now.duration_since(self.last_time).as_secs_f32().max(0.2);
        self.last_time = now;

        let cur_disk = read_proc_diskstats();
        let mut tot_r = 0.0f32;
        let mut tot_w = 0.0f32;
        let mut per_dev = HashMap::new();
        for (dev, &(r_sec, w_sec)) in &cur_disk {
            if let Some(&(pr, pw)) = self.last_disk.get(dev) {
                let r_mb = (r_sec.saturating_sub(pr) as f32 * 512.0) / (dt * 1024.0 * 1024.0);
                let w_mb = (w_sec.saturating_sub(pw) as f32 * 512.0) / (dt * 1024.0 * 1024.0);
                tot_r += r_mb;
                tot_w += w_mb;
                per_dev.insert(dev.clone(), (r_mb, w_mb));
            }
        }
        self.last_disk = cur_disk;

        let cur_vm = read_vm_pages();
        let ram_io = match (cur_vm, self.last_vm_pages) {
            (Some(c), Some(p)) => (c.saturating_sub(p) as f32 * 1024.0) / (dt * 1024.0 * 1024.0),
            _ => 0.0,
        };
        self.last_vm_pages = cur_vm;

        (tot_r, tot_w, per_dev, ram_io)
    }
}

fn read_proc_diskstats() -> HashMap<String, (u64, u64)> {
    let mut map = HashMap::new();
    let Ok(txt) = fs::read_to_string("/proc/diskstats") else {
        return map;
    };
    for line in txt.lines() {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() >= 10 {
            let name = cols[2];
            let is_whole_disk = (name.starts_with("nvme") && !name.contains('p'))
                || (name.starts_with("sd") && name.chars().last().is_some_and(|c| c.is_ascii_alphabetic()));
            if is_whole_disk {
                let r_sec: u64 = cols[5].parse().unwrap_or(0);
                let w_sec: u64 = cols[9].parse().unwrap_or(0);
                map.insert(name.to_string(), (r_sec, w_sec));
            }
        }
    }
    map
}

fn read_vm_pages() -> Option<u64> {
    let txt = fs::read_to_string("/proc/vmstat").ok()?;
    let mut kb = 0u64;
    for line in txt.lines() {
        if let Some(rest) = line.strip_prefix("pgpgin ") {
            kb = kb.saturating_add(rest.trim().parse::<u64>().unwrap_or(0));
        } else if let Some(rest) = line.strip_prefix("pgpgout ") {
            kb = kb.saturating_add(rest.trim().parse::<u64>().unwrap_or(0));
        }
    }
    Some(kb)
}

pub struct LinuxRaplReader {
    last_uj: Option<u64>,
    last_time: Instant,
}

impl LinuxRaplReader {
    pub fn new() -> Self {
        let uj = read_rapl_uj();
        Self {
            last_uj: uj,
            last_time: Instant::now(),
        }
    }

    pub fn poll_cpu_watts(&mut self) -> Option<f32> {
        let cur = read_rapl_uj()?;
        let now = Instant::now();
        let dt = now.duration_since(self.last_time).as_secs_f64();
        let prev = self.last_uj;
        self.last_uj = Some(cur);
        self.last_time = now;

        if let Some(p) = prev {
            if cur >= p && dt > 0.05 {
                let watts = ((cur - p) as f64 / 1_000_000.0) / dt;
                if watts > 0.2 && watts < 400.0 {
                    return Some(watts as f32);
                }
            }
        }
        None
    }
}

fn read_rapl_uj() -> Option<u64> {
    let candidates = [
        "/sys/class/powercap/intel-rapl:0/energy_uj",
        "/sys/class/powercap/intel-rapl/intel-rapl:0/energy_uj",
    ];
    for c in &candidates {
        if let Ok(s) = fs::read_to_string(c) {
            if let Ok(v) = s.trim().parse::<u64>() {
                return Some(v);
            }
        }
    }
    None
}

pub fn read_cpu_temp() -> Option<f32> {
    let mut acpi_fallback = None;
    if let Ok(entries) = fs::read_dir("/sys/class/hwmon") {
        for entry in entries.flatten() {
            let p = entry.path();
            let name = fs::read_to_string(p.join("name"))
                .unwrap_or_default()
                .trim()
                .to_lowercase();
            // AMD Ryzen k10temp/zenpower may expose Tdie on temp2_input and Tctl on temp1_input
            if name.contains("k10temp") || name.contains("zenpower") {
                for file in ["temp2_input", "temp1_input", "temp3_input"] {
                    if let Ok(raw) = fs::read_to_string(p.join(file)) {
                        if let Ok(mc) = raw.trim().parse::<f32>() {
                            let c = mc / 1000.0;
                            if c > 10.0 && c < 115.0 {
                                return Some(c.round());
                            }
                        }
                    }
                }
            }
            if let Ok(raw) = fs::read_to_string(p.join("temp1_input")) {
                if let Ok(mc) = raw.trim().parse::<f32>() {
                    let c = mc / 1000.0;
                    if c > 10.0 && c < 115.0 {
                        if name.contains("coretemp") || name.contains("x86_pkg_temp") {
                            return Some(c.round());
                        }
                        if (name.contains("acpitz")
                            || name.contains("thinkpad")
                            || name.contains("asus")
                            || name.contains("dell_smm"))
                            && acpi_fallback.is_none()
                        {
                            acpi_fallback = Some(c.round());
                        }
                    }
                }
            }
        }
    }
    if acpi_fallback.is_some() {
        return acpi_fallback;
    }
    if let Ok(zones) = fs::read_dir("/sys/class/thermal") {
        for z in zones.flatten() {
            let zp = z.path();
            let ztype = fs::read_to_string(zp.join("type"))
                .unwrap_or_default()
                .trim()
                .to_lowercase();
            if ztype.contains("x86_pkg_temp") || ztype.contains("cpu") || ztype.contains("acpi") {
                if let Ok(raw) = fs::read_to_string(zp.join("temp")) {
                    if let Ok(mc) = raw.trim().parse::<f32>() {
                        let c = mc / 1000.0;
                        if c > 10.0 && c < 115.0 {
                            return Some(c.round());
                        }
                    }
                }
            }
        }
    }
    None
}

pub fn probe_physical_disks() -> Vec<PhysicalDiskInfo> {
    let mut disks = Vec::new();
    let Ok(entries) = fs::read_dir("/sys/block") else {
        return disks;
    };
    let mut idx = 0u32;
    for entry in entries.flatten() {
        let dev = entry.file_name().to_string_lossy().to_string();
        if !(dev.starts_with("nvme") || dev.starts_with("sd") || dev.starts_with("mmcblk")) {
            continue;
        }
        let base = entry.path();
        let sectors: u64 = fs::read_to_string(base.join("size"))
            .ok()
            .and_then(|s| s.trim().parse().ok())
            .unwrap_or(0);
        if sectors == 0 {
            continue;
        }
        let total_gb = (sectors as f64 * 512.0 / (1024.0 * 1024.0 * 1024.0)) as f32;

        let model = fs::read_to_string(base.join("device/model"))
            .unwrap_or_else(|_| dev.clone())
            .trim()
            .to_string();
        let rotational: u8 = fs::read_to_string(base.join("queue/rotational"))
            .ok()
            .and_then(|s| s.trim().parse().ok())
            .unwrap_or(0);

        let (interface_label, media_type, bus_raw) = if dev.starts_with("nvme") {
            ("NVMe M.2".to_string(), "NVMe M.2 SSD".to_string(), "NVMe".to_string())
        } else {
            let link = fs::read_link(base.join("device"))
                .map(|p| p.to_string_lossy().to_lowercase())
                .unwrap_or_default();
            if link.contains("usb") {
                ("USB".to_string(), if rotational == 0 { "USB SSD".to_string() } else { "USB HDD".to_string() }, "USB".to_string())
            } else if rotational == 0 {
                ("SATA SSD".to_string(), "SSD".to_string(), "SATA".to_string())
            } else {
                ("SATA HDD".to_string(), "HDD".to_string(), "SATA".to_string())
            }
        };

        let temp = find_block_hwmon_temp(&base.join("device/hwmon"));
        let raw_vendor = fs::read_to_string(base.join("device/vendor"))
            .unwrap_or_default()
            .trim()
            .to_string();
        let vendor = if !raw_vendor.is_empty() && !raw_vendor.starts_with("0x") {
            raw_vendor
        } else {
            infer_disk_vendor_from_model(&model)
        };
        let pcie_gen = fs::read_to_string(base.join("device/device/current_link_speed"))
            .ok()
            .and_then(|s| {
                if s.contains("32.0") {
                    Some(5)
                } else if s.contains("16.0") {
                    Some(4)
                } else if s.contains("8.0") {
                    Some(3)
                } else if s.contains("5.0") {
                    Some(2)
                } else if s.contains("2.5") {
                    Some(1)
                } else {
                    None
                }
            });
        let pcie_lanes = fs::read_to_string(base.join("device/device/current_link_width"))
            .ok()
            .and_then(|s| s.trim().parse::<u8>().ok());
        let is_ssd = rotational == 0 || dev.starts_with("nvme");
        let (hw_r, hw_w, link_spec) =
            infer_disk_hardware_spec(&model, &bus_raw, &interface_label, is_ssd, pcie_gen, pcie_lanes);

        disks.push(PhysicalDiskInfo {
            index: idx,
            vendor,
            model,
            total_gb,
            media_type,
            interface_label,
            link_spec,
            bus_type_raw: bus_raw,
            firmware: dev,
            temperature_c: temp,
            hardware_read_mbps: hw_r,
            hardware_write_mbps: hw_w,
            live_read_mbps: 0.0,
            live_write_mbps: 0.0,
        });
        idx += 1;
    }
    disks
}

fn find_block_hwmon_temp(hwmon_dir: &Path) -> Option<f32> {
    let entries = fs::read_dir(hwmon_dir).ok()?;
    for entry in entries.flatten() {
        if let Ok(raw) = fs::read_to_string(entry.path().join("temp1_input")) {
            if let Ok(mc) = raw.trim().parse::<f32>() {
                let c = mc / 1000.0;
                if c > 5.0 && c < 110.0 {
                    return Some(c.round());
                }
            }
        }
    }
    None
}

pub fn poll_gpu_linux(dgpu: &mut GpuInfo, igpu: &mut GpuInfo) {
    // 1. Try NVIDIA via nvidia-smi
    if let Ok(out) = Command::new("nvidia-smi")
        .args([
            "--query-gpu=name,utilization.gpu,temperature.gpu,memory.used,memory.total,clocks.gr,fan.speed,power.draw,power.limit,driver_version",
            "--format=csv,noheader,nounits",
        ])
        .output()
    {
        if out.status.success() {
            let line = String::from_utf8_lossy(&out.stdout);
            if let Some(first) = line.lines().next() {
                let parts: Vec<&str> = first.split(',').map(|s| s.trim()).collect();
                if parts.len() >= 10 {
                    dgpu.name = parts[0].to_string();
                    dgpu.is_available = true;
                    dgpu.is_integrated = false;
                    dgpu.usage_percent = parts[1].parse().unwrap_or(0.0);
                    dgpu.temperature_c = parts[2].parse().ok();
                    dgpu.used_vram_gb = parts[3].parse::<f32>().unwrap_or(0.0) / 1024.0;
                    dgpu.total_vram_gb = parts[4].parse::<f32>().unwrap_or(0.0) / 1024.0;
                    dgpu.clock_mhz = parts[5].parse().ok();
                    dgpu.fan_percent = parts[6].parse().ok();
                    dgpu.power_watts = parts[7].parse().ok();
                    dgpu.power_limit_watts = parts[8].parse().ok();
                    dgpu.driver_version = parts[9].to_string();
                }
            }
        }
    }

    // 2. Try AMD / Intel via /sys/class/drm/card*
    if let Ok(entries) = fs::read_dir("/sys/class/drm") {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if !name.starts_with("card") || name.contains('-') {
                continue;
            }
            let dev = entry.path().join("device");
            let vendor = fs::read_to_string(dev.join("vendor"))
                .unwrap_or_default()
                .trim()
                .to_lowercase();
            if vendor == "0x1002" {
                // AMD GPU
                let target = if !dgpu.is_available { &mut *dgpu } else { &mut *igpu };
                target.is_available = true;
                if target.name.is_empty() {
                    target.name = "AMD Radeon GPU".to_string();
                }
                if let Ok(u) = fs::read_to_string(dev.join("gpu_busy_percent")) {
                    target.usage_percent = u.trim().parse().unwrap_or(0.0);
                }
                if let Ok(used) = fs::read_to_string(dev.join("mem_info_vram_used")) {
                    target.used_vram_gb =
                        (used.trim().parse::<f64>().unwrap_or(0.0) / (1024.0 * 1024.0 * 1024.0)) as f32;
                }
                if let Ok(tot) = fs::read_to_string(dev.join("mem_info_vram_total")) {
                    target.total_vram_gb =
                        (tot.trim().parse::<f64>().unwrap_or(0.0) / (1024.0 * 1024.0 * 1024.0)) as f32;
                }
                if let Ok(hwmons) = fs::read_dir(dev.join("hwmon")) {
                    for hm in hwmons.flatten() {
                        for tf in ["temp1_input", "temp2_input"] {
                            if target.temperature_c.is_none() {
                                if let Ok(t) = fs::read_to_string(hm.path().join(tf)) {
                                    if let Ok(mc) = t.trim().parse::<f32>() {
                                        let c = (mc / 1000.0).round();
                                        if (10.0..=125.0).contains(&c) {
                                            target.temperature_c = Some(c);
                                        }
                                    }
                                }
                            }
                        }
                        for pf in ["power1_average", "power1_input"] {
                            if target.power_watts.is_none() {
                                if let Ok(pw) = fs::read_to_string(hm.path().join(pf)) {
                                    if let Ok(uw) = pw.trim().parse::<f32>() {
                                        let w = uw / 1_000_000.0;
                                        if (0.1..=600.0).contains(&w) {
                                            target.power_watts = Some(w);
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            } else if vendor == "0x8086" && !igpu.is_available {
                igpu.is_available = true;
                igpu.is_integrated = true;
                igpu.name = "Intel Integrated Graphics".to_string();
                if let Ok(clk) = fs::read_to_string(entry.path().join("gt_cur_freq_mhz")) {
                    igpu.clock_mhz = clk.trim().parse().ok();
                }
            }
        }
    }
}

pub fn poll_power_linux(rapl: &mut LinuxRaplReader, gpu_watts: Option<f32>, gpu_limit: Option<f32>) -> PowerInfo {
    let mut p = PowerInfo {
        cpu_watts: rapl.poll_cpu_watts(),
        gpu_watts,
        gpu_limit_watts: gpu_limit,
        ..Default::default()
    };

    if let Ok(entries) = fs::read_dir("/sys/class/power_supply") {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if !name.starts_with("BAT") {
                continue;
            }
            let base = entry.path();
            let status = fs::read_to_string(base.join("status"))
                .unwrap_or_default()
                .trim()
                .to_lowercase();
            p.on_battery = status == "discharging";
            if let Ok(cap) = fs::read_to_string(base.join("capacity")) {
                p.battery_percent = cap.trim().parse().ok();
            }
            if let Ok(pw) = fs::read_to_string(base.join("power_now")) {
                if let Ok(uw) = pw.trim().parse::<f32>() {
                    if uw > 0.0 {
                        p.battery_watts = Some(uw / 1_000_000.0);
                    }
                }
            } else if let (Ok(cur), Ok(volt)) = (
                fs::read_to_string(base.join("current_now")),
                fs::read_to_string(base.join("voltage_now")),
            ) {
                if let (Ok(ua), Ok(uv)) = (cur.trim().parse::<f64>(), volt.trim().parse::<f64>()) {
                    let w = (ua * uv) / 1e12;
                    if w > 0.5 && w < 300.0 {
                        p.battery_watts = Some(w as f32);
                    }
                }
            }
        }
    }

    if p.on_battery {
        if let Some(bw) = p.battery_watts {
            p.device_total_watts = Some(bw);
            p.source_note = "Battery / Device".to_string();
            return p;
        }
    }

    match (p.cpu_watts, p.gpu_watts) {
        (Some(cw), Some(gw)) => {
            p.device_total_watts = Some(cw + gw + 8.0);
            p.source_note = "CPU (RAPL) + GPU + Platform".to_string();
        }
        (Some(cw), None) => {
            p.device_total_watts = Some(cw + 8.0);
            p.source_note = "CPU (RAPL) + Platform".to_string();
        }
        (None, Some(gw)) => {
            p.device_total_watts = Some(gw);
            p.source_note = "GPU".to_string();
        }
        (None, None) => {}
    }

    p
}
