use crate::models::{RamModuleInfo, SystemBoardInfo};

#[derive(Debug, Clone, Default)]
pub struct SmbiosHardwareInfo {
    pub system: SystemBoardInfo,
    pub ram_modules: Vec<RamModuleInfo>,
    pub ram_total_slots: usize,
    pub ram_memory_type: String,
    pub ram_rated_mhz: u32,
    pub ram_configured_mhz: u32,
    pub ram_bandwidth_gbs: f32,
}

fn clean_smbios_str(s: &str) -> String {
    let t = s.trim();
    let l = t.to_ascii_lowercase();
    if t.is_empty()
        || l == "to be filled by o.e.m."
        || l == "default string"
        || l == "not specified"
        || l == "none"
        || l == "unknown"
        || l == "no dimm"
        || l == "not present"
        || l == "0000"
        || l == "00000000"
        || l == "system manufacturer"
        || l == "system product name"
    {
        String::new()
    } else {
        t.to_string()
    }
}

/// Decodes raw JEDEC bank/manufacturer hex codes (often placed by OEMs in SMBIOS Type 17) into clean brand names.
pub fn normalize_ram_manufacturer(raw: &str) -> String {
    let t = clean_smbios_str(raw);
    if t.is_empty() {
        return String::new();
    }
    let up = t.to_ascii_uppercase();
    let hex = up.trim_start_matches("0X");
    match hex {
        "80CE" | "CE00" | "00CE" => "Samsung".to_string(),
        "80AD" | "AD00" | "00AD" => "SK Hynix".to_string(),
        "802C" | "2C00" | "002C" => "Micron".to_string(),
        "0198" | "9801" | "8098" => "Kingston".to_string(),
        "029E" | "9E02" => "Corsair".to_string(),
        "04CD" | "CD04" => "G.Skill".to_string(),
        "059B" | "9B05" => "Crucial".to_string(),
        "04CB" | "CB04" => "ADATA".to_string(),
        "04EF" | "EF04" => "TeamGroup".to_string(),
        "0502" | "0205" => "Patriot".to_string(),
        "014F" | "4F01" => "Transcend".to_string(),
        "830B" | "0B83" => "Nanya".to_string(),
        "8551" | "5185" => "Qimonda".to_string(),
        "8634" | "3486" => "Apacer".to_string(),
        "859B" => "Crucial".to_string(),
        "855D" => "PNY".to_string(),
        "86F1" => "Lexar".to_string(),
        _ => {
            if up.contains("HYNIX") {
                "SK Hynix".to_string()
            } else if up.contains("SAMSUNG") {
                "Samsung".to_string()
            } else if up.contains("MICRON") {
                "Micron".to_string()
            } else if up.contains("KINGSTON") {
                "Kingston".to_string()
            } else if up.contains("CORSAIR") {
                "Corsair".to_string()
            } else if up.contains("CRUCIAL") {
                "Crucial".to_string()
            } else if up.contains("G.SKILL") || up.contains("GSKILL") {
                "G.Skill".to_string()
            } else {
                t
            }
        }
    }
}

pub fn decode_smbios_memory_type(code: u8) -> &'static str {
    match code {
        0x12 => "DDR",
        0x13 => "DDR2",
        0x14 => "DDR2 FB-DIMM",
        0x18 => "DDR3",
        0x1A => "DDR4",
        0x1B => "LPDDR",
        0x1C => "LPDDR2",
        0x1D => "LPDDR3",
        0x1E => "LPDDR4",
        0x22 => "DDR5",
        0x23 => "LPDDR5",
        _ => "",
    }
}

fn decode_form_factor(code: u8) -> &'static str {
    match code {
        0x09 => "DIMM",
        0x0D => "SODIMM",
        0x0C => "RIMM",
        0x0E => "SRIMM",
        0x0F => "Onboard",
        _ => "",
    }
}

fn get_string_table_entry(strings: &[&str], idx: u8) -> String {
    if idx == 0 {
        return String::new();
    }
    strings
        .get((idx - 1) as usize)
        .copied()
        .map(clean_smbios_str)
        .unwrap_or_default()
}

/// Parses raw SMBIOS structure table bytes (DMTF SMBIOS 2.1–3.7) into System, Board, BIOS, CPU socket,
/// and all physical RAM modules (DDR generation, rated & configured MHz, brand/part number, bandwidth).
pub fn parse_smbios_table(table: &[u8]) -> SmbiosHardwareInfo {
    let mut out = SmbiosHardwareInfo::default();
    let mut pos = 0usize;

    while pos + 4 <= table.len() {
        let stype = table[pos];
        let slen = table[pos + 1] as usize;
        if slen < 4 || pos + slen > table.len() {
            break;
        }
        let body = &table[pos..pos + slen];

        // Collect NUL-terminated string table immediately following the formatted section
        let mut s_pos = pos + slen;
        let mut strings: Vec<&str> = Vec::new();
        while s_pos < table.len() {
            if table[s_pos] == 0 {
                if strings.is_empty() && s_pos + 1 < table.len() && table[s_pos + 1] == 0 {
                    s_pos += 2;
                    break;
                }
                s_pos += 1;
                break;
            }
            let start = s_pos;
            while s_pos < table.len() && table[s_pos] != 0 {
                s_pos += 1;
            }
            if let Ok(s) = std::str::from_utf8(&table[start..s_pos]) {
                strings.push(s);
            } else {
                strings.push("");
            }
            if s_pos < table.len() {
                s_pos += 1; // skip NUL terminator
            }
            if s_pos < table.len() && table[s_pos] == 0 {
                s_pos += 1; // skip double-NUL end of structure
                break;
            }
        }

        match stype {
            // Type 0: BIOS Information
            0 if slen >= 6 => {
                if out.system.bios_vendor.is_empty() {
                    out.system.bios_vendor = get_string_table_entry(&strings, body[4]);
                }
                if out.system.bios_version.is_empty() {
                    out.system.bios_version = get_string_table_entry(&strings, body[5]);
                }
            }
            // Type 1: System Information (Laptop / PC Brand & Model)
            1 if slen >= 6 => {
                if out.system.system_vendor.is_empty() {
                    out.system.system_vendor = get_string_table_entry(&strings, body[4]);
                }
                if out.system.system_model.is_empty() {
                    out.system.system_model = get_string_table_entry(&strings, body[5]);
                }
            }
            // Type 2: Baseboard / Motherboard Information
            2 if slen >= 6 => {
                if out.system.board_vendor.is_empty() {
                    out.system.board_vendor = get_string_table_entry(&strings, body[4]);
                }
                if out.system.board_model.is_empty() {
                    out.system.board_model = get_string_table_entry(&strings, body[5]);
                }
            }
            // Type 4: Processor Information (Socket designation)
            4 if slen >= 5 => {
                if out.system.cpu_socket.is_empty() {
                    out.system.cpu_socket = get_string_table_entry(&strings, body[4]);
                }
            }
            // Type 17: Memory Device (Physical RAM DIMM/SODIMM)
            17 if slen >= 0x15 => {
                out.ram_total_slots += 1;
                let raw_size = u16::from_le_bytes([body[0x0C], body[0x0D]]);
                if raw_size == 0 || raw_size == 0xFFFF {
                    pos = s_pos;
                    continue;
                }
                let cap_mb: u64 = if raw_size == 0x7FFF && slen >= 0x20 {
                    let ext = u32::from_le_bytes([body[0x1C], body[0x1D], body[0x1E], body[0x1F]])
                        & 0x7FFF_FFFF;
                    ext as u64
                } else if (raw_size & 0x8000) != 0 {
                    // Granularity bit set -> KB
                    ((raw_size & 0x7FFF) as u64) / 1024
                } else {
                    raw_size as u64
                };
                if cap_mb == 0 {
                    pos = s_pos;
                    continue;
                }

                let form_factor = decode_form_factor(body[0x0E]).to_string();
                let slot = get_string_table_entry(&strings, body[0x10]);
                let mem_type = decode_smbios_memory_type(body[0x12]).to_string();

                let mut rated_mhz = if slen >= 0x17 {
                    u16::from_le_bytes([body[0x15], body[0x16]]) as u32
                } else {
                    0
                };
                if rated_mhz == 0xFFFF && slen >= 0x58 {
                    rated_mhz =
                        u32::from_le_bytes([body[0x54], body[0x55], body[0x56], body[0x57]]);
                } else if rated_mhz == 0xFFFF {
                    rated_mhz = 0;
                }

                let manufacturer = if slen >= 0x18 {
                    normalize_ram_manufacturer(&get_string_table_entry(&strings, body[0x17]))
                } else {
                    String::new()
                };
                let part_number = if slen >= 0x1B {
                    get_string_table_entry(&strings, body[0x1A])
                } else {
                    String::new()
                };

                let mut cfg_mhz = if slen >= 0x22 {
                    u16::from_le_bytes([body[0x20], body[0x21]]) as u32
                } else {
                    0
                };
                if cfg_mhz == 0xFFFF && slen >= 0x5C {
                    cfg_mhz = u32::from_le_bytes([body[0x58], body[0x59], body[0x5A], body[0x5B]]);
                } else if cfg_mhz == 0xFFFF {
                    cfg_mhz = 0;
                }
                if cfg_mhz == 0 {
                    cfg_mhz = rated_mhz;
                }
                if rated_mhz == 0 {
                    rated_mhz = cfg_mhz;
                }

                // Sanity cap for valid MHz/MT/s
                if rated_mhz > 20_000 {
                    rated_mhz = 0;
                }
                if cfg_mhz > 20_000 {
                    cfg_mhz = rated_mhz;
                }

                out.ram_modules.push(RamModuleInfo {
                    manufacturer,
                    part_number,
                    capacity_gb: (cap_mb as f32) / 1024.0,
                    memory_type: mem_type,
                    rated_speed_mhz: rated_mhz,
                    configured_speed_mhz: cfg_mhz,
                    form_factor,
                    slot,
                });
            }
            // End-of-table marker (Type 127)
            127 => break,
            _ => {}
        }

        if s_pos <= pos {
            break;
        }
        pos = s_pos;
    }

    // Aggregate top-level RAM specs (DDR generation, rated & active MHz, theoretical peak GB/s)
    if let Some(first) = out.ram_modules.first() {
        out.ram_memory_type = out
            .ram_modules
            .iter()
            .find(|m| !m.memory_type.is_empty())
            .map(|m| m.memory_type.clone())
            .unwrap_or_default();
        out.ram_rated_mhz = out
            .ram_modules
            .iter()
            .map(|m| m.rated_speed_mhz)
            .max()
            .unwrap_or(first.rated_speed_mhz);
        let active_speeds: Vec<u32> = out
            .ram_modules
            .iter()
            .map(|m| m.configured_speed_mhz)
            .filter(|&s| s > 0)
            .collect();
        out.ram_configured_mhz = active_speeds
            .iter()
            .copied()
            .min()
            .unwrap_or(out.ram_rated_mhz);

        let eff_mhz = if out.ram_configured_mhz > 0 {
            out.ram_configured_mhz
        } else {
            out.ram_rated_mhz
        };
        if eff_mhz > 0 {
            // JEDEC peak bandwidth per 64-bit channel = MT/s * 8 bytes / 1000 GB/s
            // (1 stick = 1 ch, 2+ sticks = 2 ch on consumer dual-channel, 4 sticks = 2 ch or quad)
            let eff_channels = match out.ram_modules.len() {
                0 => 1,
                1 => 1,
                2 | 3 => 2,
                4..=7 => 2,
                _ => 4,
            } as f32;
            out.ram_bandwidth_gbs = (eff_mhz as f32 * 8.0 * eff_channels) / 1000.0;
        }
    }

    out
}

/// Decodes PCI NVMe Vendor ID (from NVMe Identify Controller bytes 0..2) into brand name.
pub fn nvme_vendor_from_pci_id(vid: u16) -> &'static str {
    match vid {
        0x144D => "Samsung",
        0x1344 => "Micron",
        0x15B7 => "Western Digital",
        0x1E0F | 0x1179 => "Kioxia",
        0x1C5C => "SK Hynix",
        0x2646 => "Kingston",
        0x8086 => "Intel",
        0x1987 => "Phison",
        0x126F => "Silicon Motion",
        0x1CC1 => "ADATA",
        0x1B4B => "Marvell",
        0x1E4B => "YMTC",
        0x19E5 => "Huawei",
        0x1DBE => "InnoGrit",
        0xC0A9 => "Crucial",
        _ => "",
    }
}

/// Infers clean disk vendor brand from a model string when vendor field is empty.
pub fn infer_disk_vendor_from_model(model: &str) -> String {
    let up = model.to_ascii_uppercase();
    for (needle, brand) in [
        ("SAMSUNG", "Samsung"),
        ("MZVL", "Samsung"),
        ("MZ-V", "Samsung"),
        ("WESTERN DIGITAL", "Western Digital"),
        ("WD_BLACK", "Western Digital"),
        ("WD BLUE", "Western Digital"),
        ("WD GREEN", "Western Digital"),
        ("WDC ", "Western Digital"),
        ("WDS", "Western Digital"),
        ("SN850", "Western Digital"),
        ("SN770", "Western Digital"),
        ("SN580", "Western Digital"),
        ("SN570", "Western Digital"),
        ("SN740", "Western Digital"),
        ("SANDISK", "SanDisk"),
        ("MICRON", "Micron"),
        ("MTFDK", "Micron"),
        ("CRUCIAL", "Crucial"),
        ("CT1000", "Crucial"),
        ("CT2000", "Crucial"),
        ("CT500", "Crucial"),
        ("KINGSTON", "Kingston"),
        ("SNV2", "Kingston"),
        ("SNV3", "Kingston"),
        ("SKC3000", "Kingston"),
        ("SFYRS", "Kingston"),
        ("KIOXIA", "Kioxia"),
        ("KBG50", "Kioxia"),
        ("KBG40", "Kioxia"),
        ("TOSHIBA", "Toshiba"),
        ("SK HYNIX", "SK Hynix"),
        ("HFS", "SK Hynix"),
        ("HFM", "SK Hynix"),
        ("BC711", "SK Hynix"),
        ("PC801", "SK Hynix"),
        ("SEAGATE", "Seagate"),
        ("FIRECUDA", "Seagate"),
        ("ST1000", "Seagate"),
        ("ST2000", "Seagate"),
        ("CORSAIR", "Corsair"),
        ("MP600", "Corsair"),
        ("MP700", "Corsair"),
        ("ADATA", "ADATA"),
        ("XPG", "ADATA"),
        ("SABRENT", "Sabrent"),
        ("LEXAR", "Lexar"),
        ("NM790", "Lexar"),
        ("INTEL", "Intel"),
        ("SOLIDIGM", "Solidigm"),
        ("TEAM", "TeamGroup"),
        ("PNY", "PNY"),
        ("PATRIOT", "Patriot"),
        ("GIGABYTE", "Gigabyte"),
        ("MSI ", "MSI"),
        ("SPATIUM", "MSI"),
    ] {
        if up.contains(needle) {
            return brand.to_string();
        }
    }
    String::new()
}

/// Estimates hardware max sequential Read / Write speeds (MB/s) and PCIe/SATA link spec
/// from PCIe link gen/width (if known), model family, bus type, and media type.
pub fn infer_disk_hardware_spec(
    model: &str,
    bus_raw: &str,
    interface_label: &str,
    is_ssd: bool,
    pcie_gen: Option<u8>,
    pcie_lanes: Option<u8>,
) -> (u32, u32, String) {
    let up = model.to_ascii_uppercase();
    let iface_up = interface_label.to_ascii_uppercase();
    let bus_up = bus_raw.to_ascii_uppercase();
    let is_nvme = bus_up == "NVME" || iface_up.contains("NVME");

    // 1. Known NVMe SSD model ratings (rated sequential Read / Write MB/s + link)
    let known: &[(&str, u32, u32, &str)] = &[
        // PCIe 5.0 x4
        ("T705", 14500, 12700, "PCIe 5.0 x4"),
        ("T700", 12400, 11800, "PCIe 5.0 x4"),
        ("MP700", 10000, 10000, "PCIe 5.0 x4"),
        // Samsung NVMe
        ("990 PRO", 7450, 6900, "PCIe 4.0 x4"),
        ("990 EVO", 5000, 4200, "PCIe 4.0 x4"),
        ("980 PRO", 7000, 5100, "PCIe 4.0 x4"),
        ("MZVL2", 7000, 5100, "PCIe 4.0 x4"), // Samsung PM9A1 (OEM 980 PRO)
        ("MZ-VL2", 7000, 5100, "PCIe 4.0 x4"),
        ("PM9A1", 7000, 5100, "PCIe 4.0 x4"),
        ("PM9B1", 3600, 3000, "PCIe 4.0 x4"),
        ("980 ", 3500, 3000, "PCIe 3.0 x4"),
        ("970 EVO PLUS", 3500, 3300, "PCIe 3.0 x4"),
        ("970 EVO", 3500, 2500, "PCIe 3.0 x4"),
        ("970 PRO", 3500, 2700, "PCIe 3.0 x4"),
        ("MZVLQ", 2300, 1350, "PCIe 3.0 x4"), // Samsung PM991
        // WD / SanDisk
        ("SN850X", 7300, 6600, "PCIe 4.0 x4"),
        ("SN850", 7000, 5300, "PCIe 4.0 x4"),
        ("SN770", 5150, 4900, "PCIe 4.0 x4"),
        ("SN740", 5150, 4900, "PCIe 4.0 x4"),
        ("SN580", 4150, 4150, "PCIe 4.0 x4"),
        ("SN570", 3500, 3000, "PCIe 3.0 x4"),
        ("SN550", 2400, 1950, "PCIe 3.0 x4"),
        ("PC SN810", 6600, 5000, "PCIe 4.0 x4"),
        // Micron / Crucial
        ("T500", 7400, 7000, "PCIe 4.0 x4"),
        ("P5 PLUS", 6600, 5000, "PCIe 4.0 x4"),
        ("P3 PLUS", 5000, 4200, "PCIe 4.0 x4"),
        ("3400", 6600, 5000, "PCIe 4.0 x4"),
        ("2450", 3600, 3000, "PCIe 4.0 x4"),
        ("2400", 4500, 3600, "PCIe 4.0 x4"),
        ("MTFDKBA", 4500, 3600, "PCIe 4.0 x4"),
        ("2210", 2200, 1800, "PCIe 3.0 x4"),
        // Kingston
        ("KC3000", 7000, 7000, "PCIe 4.0 x4"),
        ("FURY RENEGADE", 7300, 7000, "PCIe 4.0 x4"),
        ("NV3", 6000, 5000, "PCIe 4.0 x4"),
        ("NV2", 3500, 2800, "PCIe 4.0 x4"),
        ("SNV2", 3500, 2800, "PCIe 4.0 x4"),
        ("OM8PGP", 4100, 2900, "PCIe 4.0 x4"),
        // SK Hynix
        ("P41", 7000, 6500, "PCIe 4.0 x4"),
        ("PC801", 7000, 6500, "PCIe 4.0 x4"),
        ("BC901", 5000, 4000, "PCIe 4.0 x4"),
        ("P31", 3500, 3200, "PCIe 3.0 x4"),
        ("BC711", 3500, 2600, "PCIe 3.0 x4"),
        // Kioxia
        ("BG6", 6000, 5300, "PCIe 4.0 x4"),
        ("BG5", 3500, 2900, "PCIe 4.0 x4"),
        ("KBG50", 3500, 2900, "PCIe 4.0 x4"),
        ("BG4", 2300, 1400, "PCIe 3.0 x4"),
        ("EXCERIA PRO", 7300, 6400, "PCIe 4.0 x4"),
        ("EXCERIA PLUS G3", 5000, 3900, "PCIe 4.0 x4"),
        ("EXCERIA G2", 2100, 1700, "PCIe 3.0 x4"),
        // Others
        ("NM790", 7400, 6500, "PCIe 4.0 x4"),
        ("FIRECUDA 530", 7300, 6900, "PCIe 4.0 x4"),
        ("MP600 PRO", 7000, 6500, "PCIe 4.0 x4"),
        ("S70 BLADE", 7400, 6800, "PCIe 4.0 x4"),
        ("670P", 3500, 2700, "PCIe 3.0 x4"),
        ("P44 PRO", 7000, 6500, "PCIe 4.0 x4"),
    ];
    for &(pat, r, w, spec) in known {
        if up.contains(pat) {
            return (r, w, spec.to_string());
        }
    }

    // 2. Live PCIe link speed & lanes (exact hardware bus ceiling!)
    if let (Some(gen), Some(lanes)) = (pcie_gen, pcie_lanes) {
        if gen >= 1 && lanes >= 1 {
            // Effective usable NVMe throughput per lane (~90% of raw PCIe payload)
            let per_lane: u32 = match gen {
                1 => 220,
                2 => 440,
                3 => 875,
                4 => 1750,
                5 => 3500,
                _ => 1750,
            };
            let max_r = per_lane.saturating_mul(lanes as u32);
            let max_w = (max_r as f32 * 0.85).round() as u32;
            return (max_r, max_w, format!("PCIe {}.0 x{}", gen, lanes));
        }
    }

    // 3. Interface / BusType hardware ceiling fallback
    if is_nvme {
        // Modern NVMe M.2 (PCIe 4.0 x4 / 3.0 x4) — report conservative PCIe 4.0/3.0 NVMe ceiling
        if iface_up.contains("VMD") || iface_up.contains("RAID") {
            return (7000, 5000, "NVMe PCIe 4.0 x4".to_string());
        }
        return (3500, 3000, "NVMe PCIe x4".to_string());
    }
    if bus_up == "SATA" || iface_up.contains("SATA") {
        if is_ssd {
            return (550, 500, "SATA III (6 Gb/s)".to_string());
        } else {
            return (180, 160, "SATA HDD".to_string());
        }
    }
    if bus_up == "USB" || iface_up.contains("USB") {
        if is_ssd {
            return (500, 450, "USB 3.x".to_string());
        } else {
            return (140, 120, "USB HDD".to_string());
        }
    }
    if is_ssd {
        (550, 500, "SSD".to_string())
    } else {
        (160, 140, "HDD".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smbios_parses_ddr5_ram_and_board_info() {
        let mut buf: Vec<u8> = Vec::new();
        // Type 1: System Info (Acer Nitro AN16-51)
        buf.extend_from_slice(&[1, 8, 0, 0, 1, 2, 0, 0]);
        buf.extend_from_slice(b"Acer\0Nitro AN16-51\0\0");

        // Type 2: Baseboard (ASUS ROG STRIX)
        buf.extend_from_slice(&[2, 8, 1, 0, 1, 2, 0, 0]);
        buf.extend_from_slice(b"ASUS\0ROG STRIX B650E\0\0");

        // Type 17: 2x 8GB DDR5-4800 Samsung SODIMM (0x22 = DDR5, 0x0D = SODIMM, 8192 MB = 0x2000)
        for slot_name in ["DIMM A\0", "DIMM B\0"] {
            let mut t17 = vec![0u8; 0x24];
            t17[0] = 17;
            t17[1] = 0x24;
            t17[0x0C..0x0E].copy_from_slice(&8192u16.to_le_bytes());
            t17[0x0E] = 0x0D; // SODIMM
            t17[0x10] = 1; // Device Locator
            t17[0x12] = 0x22; // DDR5
            t17[0x15..0x17].copy_from_slice(&4800u16.to_le_bytes());
            t17[0x17] = 2; // Manufacturer ("80CE" -> Samsung)
            t17[0x1A] = 3; // Part Number
            t17[0x20..0x22].copy_from_slice(&4800u16.to_le_bytes());
            buf.extend_from_slice(&t17);
            buf.extend_from_slice(slot_name.as_bytes());
            buf.extend_from_slice(b"80CE\0M425R1GB4BB0-CQKOL\0\0");
        }

        // End of table (Type 127)
        buf.extend_from_slice(&[127, 4, 0, 0, 0, 0]);

        let info = parse_smbios_table(&buf);
        assert_eq!(info.system.system_vendor, "Acer");
        assert_eq!(info.system.system_model, "Nitro AN16-51");
        assert_eq!(info.system.board_vendor, "ASUS");
        assert_eq!(info.system.board_model, "ROG STRIX B650E");
        assert_eq!(info.ram_modules.len(), 2);
        assert_eq!(info.ram_memory_type, "DDR5");
        assert_eq!(info.ram_rated_mhz, 4800);
        assert_eq!(info.ram_configured_mhz, 4800);
        assert_eq!(info.ram_modules[0].manufacturer, "Samsung");
        assert_eq!(info.ram_modules[0].part_number, "M425R1GB4BB0-CQKOL");
        assert!((info.ram_bandwidth_gbs - 76.8).abs() < 0.2);
    }

    #[test]
    fn disk_spec_inference_matches_known_and_pcie_links() {
        let (r, w, spec) = infer_disk_hardware_spec(
            "SAMSUNG MZVL21T0HCLR-00B00",
            "NVMe",
            "NVMe M.2",
            true,
            None,
            None,
        );
        assert_eq!((r, w), (7000, 5100));
        assert_eq!(spec, "PCIe 4.0 x4");
        assert_eq!(infer_disk_vendor_from_model("SAMSUNG MZVL21T0HCLR-00B00"), "Samsung");

        let (r2, _, spec2) = infer_disk_hardware_spec("Generic NVMe", "NVMe", "NVMe M.2", true, Some(3), Some(4));
        assert_eq!(r2, 3500);
        assert_eq!(spec2, "PCIe 3.0 x4");
    }
}
