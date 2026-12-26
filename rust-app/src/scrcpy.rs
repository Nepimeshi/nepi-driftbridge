use std::io::Read;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use crate::settings::{InputMode, ScrcpySettings};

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
        let output = run_with_timeout(&install.adb_exe, &["devices", "-l"], Duration::from_secs(6))?;
        Ok(parse_adb_devices(&output))
    }

    pub fn connect_wifi(&self, install: &ScrcpyInstall, address: &str) -> Result<String, String> {
        let addr = address.trim();
        if addr.is_empty() {
            return Err("Enter your phone's IP:Port (for example 192.168.1.42:5555).".into());
        }
        let target = if addr.contains(':') { addr.to_string() } else { format!("{addr}:5555") };
        let out = run_with_timeout(&install.adb_exe, &["connect", &target], Duration::from_secs(10))?;
        let trimmed = out.trim().to_string();
        if trimmed.to_ascii_lowercase().contains("failed")
            || trimmed.to_ascii_lowercase().contains("cannot connect")
        {
            return Err(trimmed);
        }
        Ok(trimmed)
    }

    pub fn pair_wifi(&self, install: &ScrcpyInstall, pair_address: &str, code: &str) -> Result<String, String> {
        let addr = pair_address.trim();
        let pin = code.trim();
        if addr.is_empty() || pin.is_empty() {
            return Err("Enter both the pairing IP:Port and the 6-digit pairing code.".into());
        }
        let out = run_with_timeout(&install.adb_exe, &["pair", addr, pin], Duration::from_secs(12))?;
        let trimmed = out.trim().to_string();
        if trimmed.to_ascii_lowercase().contains("failed") {
            return Err(trimmed);
        }
        Ok(trimmed)
    }

    pub fn disconnect_wifi(&self, install: &ScrcpyInstall) -> Result<String, String> {
        run_with_timeout(&install.adb_exe, &["disconnect"], Duration::from_secs(6))
    }

    pub fn list_encoders(&self, install: &ScrcpyInstall, phone_serial: Option<&str>) -> Result<(Vec<String>, Vec<String>), String> {
        let mut args: Vec<String> = vec!["--list-encoders".into()];
        if let Some(serial) = phone_serial {
            if !serial.trim().is_empty() {
                args.push("-s".into());
                args.push(serial.trim().into());
            }
        }
        let arg_refs: Vec<&str> = args.iter().map(String::as_str).collect();
        let output = run_with_timeout(&install.scrcpy_exe, &arg_refs, Duration::from_secs(8))?;
        Ok(parse_encoders(&output))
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
        self.running_child = None;
    }
}

fn run_with_timeout(exe: &Path, args: &[&str], timeout: Duration) -> Result<String, String> {
    let mut child = Command::new(exe)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|e| format!("Could not run {}: {e}", exe.display()))?;

    let start = Instant::now();
    let exit = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) if start.elapsed() >= timeout => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("Timed out running {}.", exe.file_name().unwrap_or_default().to_string_lossy()));
            }
            Ok(None) => thread::sleep(Duration::from_millis(25)),
            Err(e) => {
                let _ = child.kill();
                return Err(format!("Failed waiting for command: {e}"));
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
            format!("Command failed with code {:?}", exit.code())
        } else {
            msg.to_string()
        });
    }

    Ok(format!("{stdout}\n{stderr}"))
}

pub fn is_official_scrcpy_url(url: &str) -> bool {
    url.starts_with(OFFICIAL_RELEASE_PREFIX) && url.to_ascii_lowercase().ends_with(".zip")
}

pub fn build_scrcpy_args(phone_serial: Option<&str>, settings: &ScrcpySettings) -> Vec<String> {
    // SDK mouse requires video playback; automatically fall back to disabled when video is off
    // so audio-only + gamepad forwarding connects cleanly instead of aborting.
    let effective_mouse = if !settings.video_enabled && settings.mouse_mode == InputMode::Sdk {
        InputMode::Disabled
    } else {
        settings.mouse_mode
    };

    let mut args = vec![
        format!("--gamepad={}", settings.gamepad_mode.as_arg()),
        format!("--keyboard={}", settings.keyboard_mode.as_arg()),
        format!("--mouse={}", effective_mouse.as_arg()),
        "--window-title".into(),
        "Nepi DriftBridge - Phone".into(),
    ];

    // Video options
    if !settings.video_enabled {
        args.push("--no-video".into());
    } else {
        args.push(format!("--video-bit-rate={}M", settings.video_bitrate_mbps.clamp(1, 100)));
        args.push(format!("--video-codec={}", settings.video_codec.as_arg()));
        if !settings.video_encoder.trim().is_empty() {
            args.push(format!("--video-encoder={}", settings.video_encoder.trim()));
        }
        if settings.max_size > 0 {
            args.push(format!("--max-size={}", settings.max_size));
        }
        if settings.max_fps > 0 {
            args.push(format!("--max-fps={}", settings.max_fps));
        }
        if settings.video_buffer_ms > 0 {
            args.push(format!("--video-buffer={}", settings.video_buffer_ms));
        }
        if let Some(rd) = settings.render_driver.as_arg() {
            args.push(format!("--render-driver={rd}"));
        }
    }

    // Audio / voice options
    if !settings.audio_enabled {
        args.push("--no-audio".into());
    } else {
        args.push(format!("--audio-bit-rate={}K", settings.audio_bitrate_kbps.clamp(32, 512)));
        args.push(format!("--audio-codec={}", settings.audio_codec.as_arg()));
        args.push(format!("--audio-source={}", settings.audio_source.as_arg()));
        if !settings.audio_encoder.trim().is_empty() {
            args.push(format!("--audio-encoder={}", settings.audio_encoder.trim()));
        }
        if settings.audio_buffer_ms > 0 {
            args.push(format!("--audio-buffer={}", settings.audio_buffer_ms));
        }
        if settings.audio_dup {
            args.push("--audio-dup".into());
        }
    }

    // Display, window & behavior
    if settings.keep_awake {
        args.push("--stay-awake".into());
    }
    if settings.turn_screen_off {
        args.push("--turn-screen-off".into());
    }
    if settings.power_off_on_close {
        args.push("--power-off-on-close".into());
    }
    if settings.fullscreen {
        args.push("--fullscreen".into());
    }
    if settings.always_on_top {
        args.push("--always-on-top".into());
    }
    if settings.borderless {
        args.push("--window-borderless".into());
    }
    if settings.show_touches {
        args.push("--show-touches".into());
    }
    if settings.no_clipboard_autosync {
        args.push("--no-clipboard-autosync".into());
    }
    if settings.kill_adb_on_close {
        args.push("--kill-adb-on-close".into());
    }
    if settings.video_enabled {
        if let Some(orient) = settings.orientation.as_arg() {
            args.push(format!("--display-orientation={orient}"));
        }
    }

    if settings.wifi_enabled {
        let addr = settings.wifi_address.trim();
        if !addr.is_empty() {
            let target = if addr.contains(':') {
                addr.to_string()
            } else {
                format!("{addr}:5555")
            };
            args.push(format!("--tcpip={target}"));
        } else {
            args.push("--tcpip".into());
            if let Some(serial) = phone_serial {
                if !serial.trim().is_empty() {
                    args.push("-s".into());
                    args.push(serial.trim().into());
                }
            }
        }
    } else if let Some(serial) = phone_serial {
        if !serial.trim().is_empty() {
            args.push("-s".into());
            args.push(serial.trim().into());
        }
    }

    for extra in settings.extra_args.split_whitespace() {
        if !extra.is_empty() {
            args.push(extra.to_string());
        }
    }

    args
}

pub fn parse_encoders(output: &str) -> (Vec<String>, Vec<String>) {
    let mut video = Vec::new();
    let mut audio = Vec::new();
    for raw in output.lines() {
        let line = raw.trim();
        if let Some(pos) = line.find("--video-encoder=") {
            let rest = &line[pos + "--video-encoder=".len()..];
            let name = rest.split_whitespace().next().unwrap_or("").trim();
            if !name.is_empty() && !video.iter().any(|v| v == name) {
                video.push(name.to_string());
            }
        } else if let Some(pos) = line.find("--audio-encoder=") {
            let rest = &line[pos + "--audio-encoder=".len()..];
            let name = rest.split_whitespace().next().unwrap_or("").trim();
            if !name.is_empty() && !audio.iter().any(|a| a == name) {
                audio.push(name.to_string());
            }
        }
    }
    (video, audio)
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
    use crate::settings::{AudioCodec, AudioSource, DisplayOrientation, GamepadMode, InputMode, RenderDriver, VideoCodec};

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
        assert!(args.contains(&"--video-bit-rate=20M".to_string()));
        assert!(args.contains(&"--video-codec=h265".to_string()));
        assert!(args.contains(&"--max-fps=60".to_string()));
        assert!(args.contains(&"--audio-bit-rate=192K".to_string()));
        assert!(args.contains(&"--audio-codec=opus".to_string()));
        assert!(args.contains(&"--audio-source=output".to_string()));
        assert!(args.contains(&"--stay-awake".to_string()));
        assert!(args.contains(&"-s".to_string()));
        assert!(args.contains(&"RFCW1234567".to_string()));
    }

    #[test]
    fn builds_high_bitrate_video_voice_and_window_flags() {
        let s = ScrcpySettings {
            gamepad_mode: GamepadMode::Aoa,
            keyboard_mode: InputMode::Uhid,
            mouse_mode: InputMode::Disabled,
            video_enabled: true,
            video_bitrate_mbps: 30,
            video_codec: VideoCodec::H265,
            video_encoder: "OMX.qcom.video.encoder.hevc".into(),
            max_size: 1920,
            max_fps: 120,
            video_buffer_ms: 16,
            render_driver: RenderDriver::Direct3D,
            audio_enabled: true,
            audio_bitrate_kbps: 256,
            audio_codec: AudioCodec::Aac,
            audio_source: AudioSource::Mic,
            audio_encoder: String::new(),
            audio_buffer_ms: 50,
            audio_dup: true,
            keep_awake: false,
            turn_screen_off: true,
            power_off_on_close: true,
            fullscreen: true,
            always_on_top: true,
            borderless: true,
            show_touches: true,
            no_clipboard_autosync: true,
            kill_adb_on_close: true,
            orientation: DisplayOrientation::Deg90,
            extra_args: "--crop=1080:1920:0:0 --print-fps".into(),
            ..Default::default()
        };
        let args = build_scrcpy_args(None, &s);
        for expected in [
            "--gamepad=aoa",
            "--keyboard=uhid",
            "--mouse=disabled",
            "--video-bit-rate=30M",
            "--video-codec=h265",
            "--video-encoder=OMX.qcom.video.encoder.hevc",
            "--max-size=1920",
            "--max-fps=120",
            "--video-buffer=16",
            "--render-driver=direct3d",
            "--audio-bit-rate=256K",
            "--audio-codec=aac",
            "--audio-source=mic",
            "--audio-buffer=50",
            "--audio-dup",
            "--turn-screen-off",
            "--power-off-on-close",
            "--fullscreen",
            "--always-on-top",
            "--window-borderless",
            "--show-touches",
            "--no-clipboard-autosync",
            "--kill-adb-on-close",
            "--display-orientation=90",
            "--crop=1080:1920:0:0",
            "--print-fps",
        ] {
            assert!(args.contains(&expected.to_string()), "missing {expected} in {args:?}");
        }
    }

    #[test]
    fn no_video_disables_sdk_mouse_automatically() {
        let mut s = ScrcpySettings::default();
        s.video_enabled = false;
        s.mouse_mode = InputMode::Sdk;
        let args = build_scrcpy_args(None, &s);
        assert!(args.contains(&"--no-video".to_string()));
        assert!(args.contains(&"--gamepad=uhid".to_string()));
        assert!(args.contains(&"--mouse=disabled".to_string()));
        assert!(!args.contains(&"--mouse=sdk".to_string()));
    }

    #[test]
    fn builds_wifi_tcpip_args() {
        let mut s = ScrcpySettings::default();
        s.wifi_enabled = true;
        let auto_args = build_scrcpy_args(Some("ABC123"), &s);
        assert!(auto_args.contains(&"--tcpip".to_string()));
        assert!(auto_args.contains(&"-s".to_string()));

        s.wifi_address = "192.168.1.50".into();
        let ip_args = build_scrcpy_args(Some("ABC123"), &s);
        assert!(ip_args.contains(&"--tcpip=192.168.1.50:5555".to_string()));
        assert!(!ip_args.contains(&"-s".to_string()));

        s.wifi_address = "192.168.1.50:41234".into();
        let port_args = build_scrcpy_args(None, &s);
        assert!(port_args.contains(&"--tcpip=192.168.1.50:41234".to_string()));
    }

    #[test]
    fn parses_device_encoders_output() {
        let sample = "
List of video encoders:
    --video-codec=h264 --video-encoder=OMX.qcom.video.encoder.avc (hw)
    --video-encoder=c2.android.avc.encoder (sw)
List of audio encoders:
    --audio-codec=opus --audio-encoder=c2.android.opus.encoder (sw)
    --audio-encoder=OMX.google.aac.encoder (sw)
";
        let (v, a) = parse_encoders(sample);
        assert!(v.contains(&"c2.android.avc.encoder".to_string()));
        assert!(a.contains(&"OMX.google.aac.encoder".to_string()));
    }

    #[test]
    fn rejects_non_official_scrcpy_urls() {
        assert!(is_official_scrcpy_url(FALLBACK_SCRCPY_URL));
        assert!(!is_official_scrcpy_url("https://evil.example.com/scrcpy-win64.zip"));
        assert!(!is_official_scrcpy_url("https://github.com/Genymobile/scrcpy/releases/download/v5.2/scrcpy.exe"));
    }
}
