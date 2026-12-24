use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use sha2::{Digest, Sha256};
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegEnumKeyExW, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_LOCAL_MACHINE, KEY_READ,
};
use crate::hidhide::find_cli_path;

pub const VIGEMBUS_URL: &str = "https://github.com/nefarius/ViGEmBus/releases";
pub const HIDHIDE_URL: &str = "https://github.com/nefarius/HidHide/releases";

#[derive(Debug, Clone)]
pub struct DependencyItem {
    pub name: &'static str,
    pub installed: bool,
    pub detected_version: String,
    pub verified_version: &'static str,
    pub status_text: String,
    pub is_retired: bool,
    pub retirement_note: Option<&'static str>,
    pub official_url: &'static str,
}

pub fn detect_all() -> Vec<DependencyItem> {
    let vigem_ver = find_uninstall_version(&["ViGEm Bus Driver", "ViGEmBus"]);
    let hidhide_ver = find_uninstall_version(&["HidHide"]);
    let cli_path = find_cli_path();

    vec![
        DependencyItem {
            name: "ViGEmBus Driver",
            installed: vigem_ver.is_some(),
            detected_version: vigem_ver.clone().unwrap_or_else(|| "Not installed".into()),
            verified_version: "1.22.0",
            status_text: if vigem_ver.is_some() {
                "Installed and ready for virtual Xbox 360 output".into()
            } else {
                "Missing — required to create the virtual Xbox 360 controller".into()
            },
            is_retired: true,
            retirement_note: Some("Upstream ViGEmBus was archived in November 2023. The backend stays modular so a newer driver can replace it later."),
            official_url: VIGEMBUS_URL,
        },
        DependencyItem {
            name: "HidHide Driver",
            installed: hidhide_ver.is_some(),
            detected_version: hidhide_ver.clone().unwrap_or_else(|| "Not installed".into()),
            verified_version: "1.5.230",
            status_text: if hidhide_ver.is_some() {
                "Installed — hides your physical controller automatically".into()
            } else {
                "Missing — required to prevent double inputs in games".into()
            },
            is_retired: false,
            retirement_note: None,
            official_url: HIDHIDE_URL,
        },
        DependencyItem {
            name: "HidHideCLI",
            installed: cli_path.is_some(),
            detected_version: if cli_path.is_some() {
                hidhide_ver.unwrap_or_else(|| "Present".into())
            } else {
                "Not installed".into()
            },
            verified_version: "1.5.230",
            status_text: match cli_path {
                Some(p) => format!("Found at {}", p.display()),
                None => "Missing — bundled with the official HidHide installer".into(),
            },
            is_retired: false,
            retirement_note: None,
            official_url: HIDHIDE_URL,
        },
        DependencyItem {
            name: "Native Rust Runtime",
            installed: true,
            detected_version: "Built-in (no .NET required)".into(),
            verified_version: "Native x64",
            status_text: "Single standalone executable — ideal for low-end PCs".into(),
            is_retired: false,
            retirement_note: None,
            official_url: "",
        },
    ]
}

#[allow(dead_code)]
pub fn verify_sha256(file_path: &Path, expected_hex: &str) -> Result<bool, String> {
    let bytes = std::fs::read(file_path).map_err(|e| format!("Could not read file: {e}"))?;
    let hash = hex::encode_upper(Sha256::digest(&bytes));
    Ok(hash.eq_ignore_ascii_case(expected_hex.trim()))
}

fn find_uninstall_version(matches: &[&str]) -> Option<String> {
    const PATHS: &[&str] = &[
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
        r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall",
    ];
    for sub in PATHS {
        if let Some(v) = scan_key(HKEY_LOCAL_MACHINE, sub, matches) {
            return Some(v);
        }
    }
    None
}

fn scan_key(root: HKEY, sub_path: &str, matches: &[&str]) -> Option<String> {
    unsafe {
        let wide_sub = to_wide(sub_path);
        let mut hkey: HKEY = std::ptr::null_mut();
        if RegOpenKeyExW(root, wide_sub.as_ptr(), 0, KEY_READ, &mut hkey) != 0 {
            return None;
        }
        let mut index = 0u32;
        let mut name_buf = [0u16; 256];
        let mut found = None;
        loop {
            let mut name_len = name_buf.len() as u32;
            let res = RegEnumKeyExW(
                hkey,
                index,
                name_buf.as_mut_ptr(),
                &mut name_len,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            );
            if res != 0 {
                break;
            }
            index += 1;
            let child_name = String::from_utf16_lossy(&name_buf[..name_len as usize]);
            let full = format!("{sub_path}\\{child_name}");
            let wide_full = to_wide(&full);
            let mut child_key: HKEY = std::ptr::null_mut();
            if RegOpenKeyExW(root, wide_full.as_ptr(), 0, KEY_READ, &mut child_key) == 0 {
                if let Some(display_name) = query_reg_string(child_key, "DisplayName") {
                    if matches
                        .iter()
                        .any(|m| display_name.to_ascii_lowercase().contains(&m.to_ascii_lowercase()))
                    {
                        found = query_reg_string(child_key, "DisplayVersion").or(Some("Installed".into()));
                        RegCloseKey(child_key);
                        break;
                    }
                }
                RegCloseKey(child_key);
            }
        }
        RegCloseKey(hkey);
        found
    }
}

unsafe fn query_reg_string(key: HKEY, value_name: &str) -> Option<String> {
    let wide_val = to_wide(value_name);
    let mut data = [0u8; 512];
    let mut size = data.len() as u32;
    let mut kind = 0u32;
    if RegQueryValueExW(key, wide_val.as_ptr(), std::ptr::null_mut(), &mut kind, data.as_mut_ptr(), &mut size) != 0 {
        return None;
    }
    if size <= 2 {
        return None;
    }
    let units = (size as usize / 2).min(data.len() / 2);
    let wide: Vec<u16> = (0..units)
        .map(|i| u16::from_le_bytes([data[i * 2], data[i * 2 + 1]]))
        .collect();
    let len = wide.iter().position(|&c| c == 0).unwrap_or(wide.len());
    Some(String::from_utf16_lossy(&wide[..len]))
}

fn to_wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_verification_works() {
        let p = std::env::temp_dir().join(format!("nepi_hash_{}.bin", std::process::id()));
        std::fs::write(&p, b"nepi-driftbridge").unwrap();
        let good = hex::encode_upper(Sha256::digest(b"nepi-driftbridge"));
        assert!(verify_sha256(&p, &good).unwrap());
        assert!(!verify_sha256(&p, "0000000000000000000000000000000000000000000000000000000000000000").unwrap());
        let _ = std::fs::remove_file(&p);
    }
}
