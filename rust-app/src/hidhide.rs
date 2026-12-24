use std::collections::HashSet;
use std::io::Read;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::CloseHandle;
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::Threading::{OpenProcess, TerminateProcess, PROCESS_TERMINATE};
use crate::devices::is_virtual_device_id;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const CLI_TIMEOUT: Duration = Duration::from_secs(8);

pub const KNOWN_CLI_PATHS: &[&str] = &[
    r"C:\Program Files\Nefarius Software Solutions\HidHide\x64\HidHideCLI.exe",
    r"C:\Program Files\Nefarius Software Solutions\HidHide\HidHideCLI.exe",
    r"C:\Program Files (x86)\Nefarius Software Solutions\HidHide\HidHideCLI.exe",
];

#[derive(Debug, Clone)]
pub struct HidHideStatus {
    pub available: bool,
    pub cloak_enabled: bool,
    pub app_whitelisted: bool,
    pub app_count: usize,
    pub hidden_count: usize,
    pub summary: String,
    pub error: Option<String>,
}

pub struct HidHideService {
    pub cli_path: Option<PathBuf>,
    cli_lock: Mutex<()>,
    session_hidden: Mutex<HashSet<String>>,
}

impl Default for HidHideService {
    fn default() -> Self {
        Self::new()
    }
}

impl HidHideService {
    pub fn new() -> Self {
        let cli_path = KNOWN_CLI_PATHS
            .iter()
            .map(PathBuf::from)
            .find(|p| p.exists());
        Self {
            cli_path,
            cli_lock: Mutex::new(()),
            session_hidden: Mutex::new(HashSet::new()),
        }
    }

    pub fn is_available(&self) -> bool {
        self.cli_path.is_some()
    }

    pub fn session_hidden_count(&self) -> usize {
        self.session_hidden.lock().map(|s| s.len()).unwrap_or(0)
    }

    pub fn get_status(&self, exe_path: &str) -> HidHideStatus {
        if !self.is_available() {
            return HidHideStatus {
                available: false,
                cloak_enabled: false,
                app_whitelisted: false,
                app_count: 0,
                hidden_count: 0,
                summary: "HidHideCLI.exe not found".into(),
                error: Some("HidHide is not installed.".into()),
            };
        }

        if is_process_running("HidHideClient.exe") {
            return HidHideStatus {
                available: true,
                cloak_enabled: false,
                app_whitelisted: false,
                app_count: 0,
                hidden_count: 0,
                summary: "Close HidHide Configuration Client first".into(),
                error: Some(
                    "HidHide Configuration Client (HidHideClient.exe) is open. Close it so Nepi DriftBridge can access HidHide exclusively.".into(),
                ),
            };
        }

        let _guard = self.cli_lock.lock().unwrap();
        terminate_stale_cli_processes();

        let cloak = self.run_unlocked(&["--cloak-state"]);
        let apps = self.run_unlocked(&["--app-list"]);
        let devs = self.run_unlocked(&["--dev-list"]);

        let (cloak_out, cloak_err) = match cloak {
            Ok(o) => (o, None),
            Err(e) => (String::new(), Some(e)),
        };
        let app_list = apps.map(|o| parse_entries(&o, "--app-reg")).unwrap_or_default();
        let dev_list = devs.map(|o| parse_entries(&o, "--dev-hide")).unwrap_or_default();

        let cloak_on = parse_on_state(&cloak_out);
        let whitelisted = app_list.iter().any(|a| a.eq_ignore_ascii_case(exe_path));
        let summary = if let Some(ref err) = cloak_err {
            err.clone()
        } else {
            format!(
                "Cloak {} | {} | {} app(s) | {} hidden",
                if cloak_on { "ON" } else { "OFF" },
                if whitelisted { "App authorized" } else { "Not yet authorized" },
                app_list.len(),
                dev_list.len()
            )
        };

        HidHideStatus {
            available: true,
            cloak_enabled: cloak_on,
            app_whitelisted: whitelisted,
            app_count: app_list.len(),
            hidden_count: dev_list.len(),
            summary,
            error: cloak_err,
        }
    }

    pub fn get_cloak_state(&self) -> Result<bool, String> {
        let _guard = self.cli_lock.lock().unwrap();
        self.ensure_exclusive_access()?;
        let out = self.run_unlocked(&["--cloak-state"])?;
        Ok(parse_on_state(&out))
    }

    pub fn is_app_whitelisted(&self, exe_path: &str) -> Result<bool, String> {
        let _guard = self.cli_lock.lock().unwrap();
        self.ensure_exclusive_access()?;
        let out = self.run_unlocked(&["--app-list"])?;
        let entries = parse_entries(&out, "--app-reg");
        Ok(entries.iter().any(|a| a.eq_ignore_ascii_case(exe_path)))
    }

    pub fn register_app(&self, exe_path: &str) -> Result<(), String> {
        let _guard = self.cli_lock.lock().unwrap();
        self.ensure_exclusive_access()?;
        let existing = parse_entries(&self.run_unlocked(&["--app-list"])?, "--app-reg");
        if existing.iter().any(|a| a.eq_ignore_ascii_case(exe_path)) {
            return Ok(());
        }
        let quoted = format!("\"{exe_path}\"");
        self.run_unlocked(&["--app-reg", &quoted])?;
        Ok(())
    }

    pub fn hide_devices(&self, paths: &[String]) -> Result<(), String> {
        let _guard = self.cli_lock.lock().unwrap();
        self.ensure_exclusive_access()?;
        let mut existing: HashSet<String> = parse_entries(&self.run_unlocked(&["--dev-list"])?, "--dev-hide")
            .into_iter()
            .map(|s| s.to_ascii_uppercase())
            .collect();

        for path in paths {
            if path.trim().is_empty() || path.to_ascii_uppercase().starts_with("XINPUT\\") {
                continue;
            }
            if is_virtual_device_id(path) {
                return Err(format!("Refusing to hide virtual Xbox 360 device ({path})."));
            }
            let key = path.to_ascii_uppercase();
            if existing.contains(&key) {
                // Already hidden by existing user configuration (e.g. UCR/XOutput). Leave ownership intact.
                continue;
            }
            let quoted = format!("\"{path}\"");
            self.run_unlocked(&["--dev-hide", &quoted])?;
            self.session_hidden.lock().unwrap().insert(path.clone());
            existing.insert(key);
        }
        Ok(())
    }

    pub fn unhide_session_devices(&self) {
        if !self.is_available() {
            return;
        }
        let _guard = self.cli_lock.lock().unwrap();
        terminate_stale_cli_processes();
        let to_unhide: Vec<String> = self.session_hidden.lock().unwrap().drain().collect();
        for path in to_unhide {
            let quoted = format!("\"{path}\"");
            let _ = self.run_unlocked(&["--dev-unhide", &quoted]);
        }
    }

    pub fn set_cloaking(&self, enabled: bool) -> Result<(), String> {
        let _guard = self.cli_lock.lock().unwrap();
        self.ensure_exclusive_access()?;
        let flag = if enabled { "--cloak-on" } else { "--cloak-off" };
        self.run_unlocked(&[flag])?;
        Ok(())
    }

    pub fn emergency_recover(&self) -> Result<(), String> {
        if !self.is_available() {
            return Err("HidHideCLI.exe was not found on this PC.".into());
        }
        let _guard = self.cli_lock.lock().unwrap();
        terminate_stale_cli_processes();
        let _ = self.run_unlocked(&["--cloak-off"]);
        let to_unhide: Vec<String> = self.session_hidden.lock().unwrap().drain().collect();
        for path in to_unhide {
            let quoted = format!("\"{path}\"");
            let _ = self.run_unlocked(&["--dev-unhide", &quoted]);
        }
        Ok(())
    }

    fn ensure_exclusive_access(&self) -> Result<(), String> {
        if is_process_running("HidHideClient.exe") {
            return Err(
                "HidHide Configuration Client (HidHideClient.exe) is open. HidHide allows only one process at a time — please close it and try again.".into(),
            );
        }
        terminate_stale_cli_processes();
        Ok(())
    }

    fn run_unlocked(&self, args: &[&str]) -> Result<String, String> {
        let cli = self
            .cli_path
            .as_deref()
            .ok_or_else(|| "HidHideCLI.exe was not found on this PC.".to_string())?;

        // Build raw command line manually so Windows paths with spaces inside quotes are preserved accurately.
        let mut cmd = Command::new(cli);
        cmd.stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .creation_flags(CREATE_NO_WINDOW);

        for arg in args {
            let trimmed = arg.trim_matches('"');
            cmd.arg(trimmed);
        }

        let mut child = cmd
            .spawn()
            .map_err(|e| format!("Failed to start HidHideCLI.exe: {e}"))?;

        let start = Instant::now();
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) if start.elapsed() >= CLI_TIMEOUT => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err("HidHideCLI.exe timed out and was terminated safely.".into());
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(25)),
                Err(e) => {
                    let _ = child.kill();
                    return Err(format!("Failed waiting for HidHideCLI.exe: {e}"));
                }
            }
        };

        let mut stdout = String::new();
        let mut stderr = String::new();
        if let Some(mut s) = child.stdout.take() {
            let _ = s.read_to_string(&mut stdout);
        }
        if let Some(mut s) = child.stderr.take() {
            let _ = s.read_to_string(&mut stderr);
        }

        if !status.success()
            || stdout.contains("Error code")
            || stderr.contains("Error code")
        {
            let mut detail = if !stderr.trim().is_empty() {
                stderr.trim().to_string()
            } else {
                stdout.trim().to_string()
            };
            if detail.is_empty() {
                detail = format!("Exit code {:?}", status.code());
            }
            if detail.contains("0x0005") || detail.contains("Access is denied") {
                detail.push_str(" (Close HidHide Configuration Client or run as Administrator.)");
            }
            return Err(detail);
        }

        Ok(stdout)
    }
}

pub fn parse_on_state(output: &str) -> bool {
    let lower = output.to_ascii_lowercase();
    if lower.contains("--cloak-on") || lower.contains("--inv-on") {
        return true;
    }
    if lower.contains("--cloak-off") || lower.contains("--inv-off") {
        return false;
    }
    if lower.contains("inactive") || lower.contains("disabled") || lower.contains("off") {
        return false;
    }
    lower.contains("active") || lower.contains("enabled") || lower.contains("on") || lower.contains("true")
}

pub fn parse_entries(output: &str, expected_prefix: &str) -> Vec<String> {
    let mut quoted = Vec::new();
    let mut chars = output.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '"' {
            let mut item = String::new();
            for next in chars.by_ref() {
                if next == '"' {
                    break;
                }
                item.push(next);
            }
            let t = item.trim();
            if !t.is_empty() {
                quoted.push(t.to_string());
            }
        }
    }
    if !quoted.is_empty() {
        return quoted;
    }

    output
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with("Error code"))
        .map(|l| {
            l.strip_prefix(expected_prefix)
                .unwrap_or(l)
                .trim()
                .trim_matches('"')
                .to_string()
        })
        .filter(|l| !l.is_empty())
        .collect()
}

pub fn find_cli_path() -> Option<&'static Path> {
    KNOWN_CLI_PATHS.iter().map(Path::new).find(|p| p.exists())
}

fn is_process_running(target_exe: &str) -> bool {
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE || snap.is_null() {
            return false;
        }
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut found = false;
        if Process32FirstW(snap, &mut entry) != 0 {
            loop {
                let len = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(entry.szExeFile.len());
                let name = String::from_utf16_lossy(&entry.szExeFile[..len]);
                if name.eq_ignore_ascii_case(target_exe) {
                    found = true;
                    break;
                }
                if Process32NextW(snap, &mut entry) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snap);
        found
    }
}

/// Safely terminates stale HidHideCLI.exe processes only. NEVER touches HidHideWatchdog.exe.
pub fn terminate_stale_cli_processes() {
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE || snap.is_null() {
            return;
        }
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        if Process32FirstW(snap, &mut entry) != 0 {
            loop {
                let len = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(entry.szExeFile.len());
                let name = String::from_utf16_lossy(&entry.szExeFile[..len]);
                // Explicit safety guard: NEVER touch HidHideWatchdog.
                if name.eq_ignore_ascii_case("HidHideCLI.exe")
                    && !name.to_ascii_lowercase().contains("watchdog")
                {
                    let handle = OpenProcess(PROCESS_TERMINATE, 0, entry.th32ProcessID);
                    if !handle.is_null() {
                        TerminateProcess(handle, 1);
                        CloseHandle(handle);
                    }
                }
                if Process32NextW(snap, &mut entry) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snap);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_cloak_states() {
        assert!(parse_on_state("--cloak-on"));
        assert!(!parse_on_state("--cloak-off"));
        assert!(parse_on_state("active"));
        assert!(!parse_on_state("inactive"));
    }

    #[test]
    fn parses_quoted_entries_preserving_existing_apps() {
        let raw = "--app-reg \"C:\\Tools\\UCR\\UCR.exe\"\n--app-reg \"C:\\Tools\\XOutput\\XOutput.exe\"";
        let apps = parse_entries(raw, "--app-reg");
        assert_eq!(apps.len(), 2);
        assert!(apps[0].contains("UCR.exe"));
        assert!(apps[1].contains("XOutput.exe"));
    }
}
