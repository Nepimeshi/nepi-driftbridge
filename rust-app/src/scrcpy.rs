use std::io::Read;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use crate::settings::ScrcpySettings;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const OFFICIAL_RELEASE_PREFIX: &str = "https://github.com/Genymobile/scrcpy/releases/download/";
const FALLBACK_SCRCPY_URL: &str =
    "https://github.com/Genymobile/scrcpy/releases/download/v5.2/scrcpy-win64-v5.2.zip";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PhoneState {
    Ready,
    Unauthorized,
    Offline,
}

impl PhoneState {
    pub fn friendly_label(&self) -> &'static str {
        match self {
            Self::Ready => "Ready",
            Self::Unauthorized => "Tap Allow on Phone",
            Self::Offline => "Unplug & Replug",
        }
    }
}

#[derive(Debug, Clone)]
pub struct AndroidPhone {
    pub serial: String,
    pub model: String,
    pub state: PhoneState,
}

impl AndroidPhone {
    pub fn display_name(&self) -> String {
        if self.model.is_empty() {
            self.serial.clone()
        } else {
            format!("{} ({})", self.model, self.serial)
        }
    }
}

#[derive(Debug, Clone)]
pub struct ScrcpyInstall {
    pub scrcpy_exe: PathBuf,
    pub adb_exe: PathBuf,
    pub is_managed: bool,
}

#[derive(Debug, Clone)]
pub enum DownloadStatus {
    Idle,
    Working(String),
    Succeeded(String),
    Failed(String),
}

pub struct ScrcpyManager {
    pub download_status: Arc<Mutex<DownloadStatus>>,
    running_child: Option<Child>,
}

impl Default for ScrcpyManager {
    fn default() -> Self {
        Self::new()
    }
}

impl ScrcpyManager {
    pub fn new() -> Self {
        Self {
            download_status: Arc::new(Mutex::new(DownloadStatus::Idle)),
            running_child: None,
        }
    }

    pub fn managed_dir() -> PathBuf {
        let local_app_data = std::env::var("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|_| PathBuf::from("."));
        local_app_data.join("NepiDriftBridge").join("scrcpy")
    }

    pub fn locate() -> Option<ScrcpyInstall> {
        let managed = Self::managed_dir();
        if let Some(found) = find_in_dir(&managed, true) {
            return Some(found);
        }

        // Fallback: check PATH (`where scrcpy.exe`)
        let output = Command::new("where.exe")
            .arg("scrcpy.exe")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .ok()?;

        if !output.status.success() {
            return None;
        }

        let stdout = String::from_utf8_lossy(&output.stdout);
        for line in stdout.lines().map(str::trim).filter(|l| !l.is_empty()) {
            let scrcpy_exe = PathBuf::from(line);
            if scrcpy_exe.exists() {
                if let Some(dir) = scrcpy_exe.parent() {
                    let adb_exe = dir.join("adb.exe");
                    if adb_exe.exists() {
                        return Some(ScrcpyInstall {
                            scrcpy_exe,
                            adb_exe,
                            is_managed: false,
                        });
                    }
                }
            }
        }

        None
    }

    pub fn is_downloading(&self) -> bool {
        matches!(*self.download_status.lock().unwrap(), DownloadStatus::Working(_))
    }

    pub fn download_state(&self) -> DownloadStatus {
        self.download_status.lock().unwrap().clone()
    }

    pub fn start_download(&self) {
        if self.is_downloading() {
            return;
        }

        let status = Arc::clone(&self.download_status);
        *status.lock().unwrap() = DownloadStatus::Working("Checking latest official scrcpy release...".into());

        thread::spawn(move || {
            let result = download_and_extract(&status);
            match result {
                Ok(msg) => *status.lock().unwrap() = DownloadStatus::Succeeded(msg),
                Err(err) => *status.lock().unwrap() = DownloadStatus::Failed(err),
            }
        });
    }

    pub fn detect_phones(&self, install: &ScrcpyInstall) -> Result<Vec<AndroidPhone>, String> {
        let mut child = Command::new(&install.adb_exe)
            .args(["devices", "-l"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map_err(|e| format!("Could not run adb.exe: {e}"))?;

        let start = Instant::now();
        let exit = loop {
            match child.try_wait() {
                Ok(Some(s)) => break s,
                Ok(None) if start.elapsed() >= Duration::from_secs(6) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err("Timed out checking for connected phones. Try unplugging and replugging USB.".into());
                }
                Ok(None) => thread::sleep(Duration::from_millis(25)),
                Err(e) => {
                    let _ = child.kill();
                    return Err(format!("Failed waiting for adb.exe: {e}"));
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

        if !exit.success() {
            let msg = stderr.trim();
            return Err(if msg.is_empty() {
                format!("adb devices failed with code {:?}", exit.code())
            } else {
                format!("adb error: {msg}")
            });
        }

        Ok(parse_adb_devices(&stdout))
    }

    pub fn is_scrcpy_running(&mut self) -> bool {
        if let Some(child) = self.running_child.as_mut() {
            match child.try_wait() {
                Ok(None) => return true,
                _ => {
                    self.running_child = None;
                    return false;
                }
            }
        }
        false
    }

    pub fn launch(&mut self, install: &ScrcpyInstall, phone_serial: Option<&str>, settings: &ScrcpySettings) -> Result<(), String> {
        if self.is_scrcpy_running() {
            return Ok(());
        }

        let args = build_scrcpy_args(phone_serial, settings);
        let child = Command::new(&install.scrcpy_exe)
            .args(&args)
            .current_dir(install.scrcpy_exe.parent().unwrap_or_else(|| Path::new(".")))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map_err(|e| format!("Failed to launch scrcpy: {e}"))?;

        self.running_child = Some(child);
        Ok(())
    }

    pub fn close(&mut self) {
        if let Some(mut child) = self.running_child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Drop for ScrcpyManager {
    fn drop(&mut self) {
        // Leave scrcpy running if user wants, or clean up handle cleanly.
        self.running_child = None;
    }
}

pub fn is_official_scrcpy_url(url: &str) -> bool {
    url.starts_with(OFFICIAL_RELEASE_PREFIX) && url.to_ascii_lowercase().ends_with(".zip")
}

pub fn build_scrcpy_args(phone_serial: Option<&str>, settings: &ScrcpySettings) -> Vec<String> {
    let mut args = vec![
        format!("--gamepad={}", settings.gamepad_mode.as_arg()),
        format!("--keyboard={}", settings.keyboard_mode.as_arg()),
        format!("--mouse={}", settings.mouse_mode.as_arg()),
        "--window-title".into(),
        "Nepi DriftBridge - Phone".into(),
    ];

    if settings.keep_awake {
        args.push("--stay-awake".into());
    }
    if settings.turn_screen_off {
        args.push("--turn-screen-off".into());
    }
    if let Some(serial) = phone_serial {
        if !serial.trim().is_empty() {
            args.push("-s".into());
            args.push(serial.trim().into());
        }
    }
    args
}

pub fn parse_adb_devices(output: &str) -> Vec<AndroidPhone> {
    let mut phones = Vec::new();
    for raw in output.lines() {
        let line = raw.trim();
        if line.is_empty()
            || line.starts_with("List of devices")
            || line.starts_with('*')
        {
            continue;
        }

        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() < 2 {
            continue;
        }

        let serial = parts[0].to_string();
        let state = match parts[1] {
            "device" => PhoneState::Ready,
            "unauthorized" => PhoneState::Unauthorized,
            _ => PhoneState::Offline,
        };

        let model = parts
            .iter()
            .find_map(|p| p.strip_prefix("model:"))
            .map(|m| m.replace('_', " "))
            .unwrap_or_default();

        phones.push(AndroidPhone { serial, model, state });
    }
    phones
}

fn find_in_dir(base: &Path, is_managed: bool) -> Option<ScrcpyInstall> {
    if !base.exists() {
        return None;
    }

    let direct_scrcpy = base.join("scrcpy.exe");
    let direct_adb = base.join("adb.exe");
    if direct_scrcpy.exists() && direct_adb.exists() {
        return Some(ScrcpyInstall {
            scrcpy_exe: direct_scrcpy,
            adb_exe: direct_adb,
            is_managed,
        });
    }

    let entries = std::fs::read_dir(base).ok()?;
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            let s = p.join("scrcpy.exe");
            let a = p.join("adb.exe");
            if s.exists() && a.exists() {
                return Some(ScrcpyInstall {
                    scrcpy_exe: s,
                    adb_exe: a,
                    is_managed,
                });
            }
        }
    }
    None
}

fn download_and_extract(status: &Arc<Mutex<DownloadStatus>>) -> Result<String, String> {
    let target_dir = ScrcpyManager::managed_dir();
    std::fs::create_dir_all(&target_dir)
        .map_err(|e| format!("Failed creating scrcpy directory: {e}"))?;

    // Resolve latest official win64 URL via GitHub API, falling back to verified v5.2 release URL.
    let resolved_url = resolve_latest_win64_url().unwrap_or_else(|| FALLBACK_SCRCPY_URL.to_string());
    if !is_official_scrcpy_url(&resolved_url) {
        return Err("Refused to download scrcpy from a non-official URL.".into());
    }

    let zip_path = target_dir.join("scrcpy-download.zip");
    *status.lock().unwrap() = DownloadStatus::Working("Downloading scrcpy from GitHub...".into());

    let ps_script = format!(
        "$ErrorActionPreference='Stop'; \
         [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12; \
         Invoke-WebRequest -Uri '{}' -OutFile '{}' -UseBasicParsing; \
         Expand-Archive -Path '{}' -DestinationPath '{}' -Force; \
         Remove-Item -Path '{}' -Force -ErrorAction SilentlyContinue",
        resolved_url.replace('\'', "''"),
        zip_path.to_string_lossy().replace('\'', "''"),
        zip_path.to_string_lossy().replace('\'', "''"),
        target_dir.to_string_lossy().replace('\'', "''"),
        zip_path.to_string_lossy().replace('\'', "''"),
    );

    let output = Command::new("powershell.exe")
        .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", &ps_script])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("Failed starting download helper: {e}"))?;

    if !output.status.success() {
        let _ = std::fs::remove_file(&zip_path);
        let err = String::from_utf8_lossy(&output.stderr);
        return Err(format!("Download failed: {}", err.trim()));
    }

    if find_in_dir(&target_dir, true).is_none() {
        return Err("Downloaded archive did not contain scrcpy.exe and adb.exe.".into());
    }

    Ok("scrcpy downloaded and ready!".into())
}

fn resolve_latest_win64_url() -> Option<String> {
    let ps = "$ErrorActionPreference='Stop'; \
              $r = Invoke-RestMethod -Uri 'https://api.github.com/repos/Genymobile/scrcpy/releases/latest' -Headers @{'User-Agent'='NepiDriftBridge'}; \
              $a = $r.assets | Where-Object { $_.name -like '*win64*.zip' } | Select-Object -First 1; \
              if ($a) { $a.browser_download_url }";
    let output = Command::new("powershell.exe")
        .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", ps])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let url = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if is_official_scrcpy_url(&url) {
        Some(url)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{GamepadMode, InputMode};

    #[test]
    fn parses_adb_device_states_accurately() {
        let sample = "\
List of devices attached
* daemon not running; starting now at tcp:5037
* daemon started successfully
RFCW1234567\tdevice product:dm3qxxx model:SM_S918B device:dm3q transport_id:1
ABC999\tunauthorized transport_id:2
OFF001\toffline transport_id:3
";
        let phones = parse_adb_devices(sample);
        assert_eq!(phones.len(), 3);
        assert_eq!(phones[0].serial, "RFCW1234567");
        assert_eq!(phones[0].model, "SM S918B");
        assert_eq!(phones[0].state, PhoneState::Ready);
        assert_eq!(phones[1].state, PhoneState::Unauthorized);
        assert_eq!(phones[2].state, PhoneState::Offline);
    }

    #[test]
    fn builds_default_uhid_gamepad_and_sdk_kb_mouse_args() {
        let s = ScrcpySettings::default();
        let args = build_scrcpy_args(Some("RFCW1234567"), &s);
        assert!(args.contains(&"--gamepad=uhid".to_string()));
        assert!(args.contains(&"--keyboard=sdk".to_string()));
        assert!(args.contains(&"--mouse=sdk".to_string()));
        assert!(args.contains(&"--stay-awake".to_string()));
        assert!(args.contains(&"-s".to_string()));
        assert!(args.contains(&"RFCW1234567".to_string()));
        assert!(!args.contains(&"--turn-screen-off".to_string()));
    }

    #[test]
    fn builds_custom_scrcpy_args() {
        let s = ScrcpySettings {
            gamepad_mode: GamepadMode::Disabled,
            keyboard_mode: InputMode::Uhid,
            mouse_mode: InputMode::Disabled,
            turn_screen_off: true,
            keep_awake: false,
        };
        let args = build_scrcpy_args(None, &s);
        assert!(args.contains(&"--gamepad=disabled".to_string()));
        assert!(args.contains(&"--keyboard=uhid".to_string()));
        assert!(args.contains(&"--mouse=disabled".to_string()));
        assert!(args.contains(&"--turn-screen-off".to_string()));
        assert!(!args.contains(&"--stay-awake".to_string()));
        assert!(!args.contains(&"-s".to_string()));
    }

    #[test]
    fn rejects_non_official_scrcpy_urls() {
        assert!(is_official_scrcpy_url(FALLBACK_SCRCPY_URL));
        assert!(!is_official_scrcpy_url("https://evil.example.com/scrcpy-win64.zip"));
        assert!(!is_official_scrcpy_url("https://github.com/Genymobile/scrcpy/releases/download/v5.2/scrcpy.exe"));
    }
}
