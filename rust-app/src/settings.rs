use std::fs;
use std::path::{Path, PathBuf};
use serde::{Deserialize, Serialize};
use crate::deadzone::DeadzoneSettings;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum GamepadMode {
    #[default]
    Uhid,
    Aoa,
    Disabled,
}

impl GamepadMode {
    pub fn as_arg(self) -> &'static str {
        match self {
            Self::Uhid => "uhid",
            Self::Aoa => "aoa",
            Self::Disabled => "disabled",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum InputMode {
    #[default]
    Sdk,
    Uhid,
    Aoa,
    Disabled,
}

impl InputMode {
    pub fn as_arg(self) -> &'static str {
        match self {
            Self::Sdk => "sdk",
            Self::Uhid => "uhid",
            Self::Aoa => "aoa",
            Self::Disabled => "disabled",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum VideoCodec {
    #[default]
    H264,
    H265,
    Av1,
    Vp8,
    Vp9,
}

impl VideoCodec {
    pub fn as_arg(self) -> &'static str {
        match self {
            Self::H264 => "h264",
            Self::H265 => "h265",
            Self::Av1 => "av1",
            Self::Vp8 => "vp8",
            Self::Vp9 => "vp9",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum RenderDriver {
    #[default]
    Auto,
    Direct3D,
    OpenGL,
    OpenGLES2,
    Software,
}

impl RenderDriver {
    pub fn as_arg(self) -> Option<&'static str> {
        match self {
            Self::Auto => None,
            Self::Direct3D => Some("direct3d"),
            Self::OpenGL => Some("opengl"),
            Self::OpenGLES2 => Some("opengles2"),
            Self::Software => Some("software"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum AudioCodec {
    #[default]
    Opus,
    Aac,
    Flac,
    Raw,
}

impl AudioCodec {
    pub fn as_arg(self) -> &'static str {
        match self {
            Self::Opus => "opus",
            Self::Aac => "aac",
            Self::Flac => "flac",
            Self::Raw => "raw",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum AudioSource {
    #[default]
    Output,
    Playback,
    Mic,
    MicVoiceComm,
    MicUnprocessed,
}

impl AudioSource {
    pub fn as_arg(self) -> &'static str {
        match self {
            Self::Output => "output",
            Self::Playback => "playback",
            Self::Mic => "mic",
            Self::MicVoiceComm => "mic-voice-communication",
            Self::MicUnprocessed => "mic-unprocessed",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum DisplayOrientation {
    #[default]
    Auto,
    Deg0,
    Deg90,
    Deg180,
    Deg270,
}

impl DisplayOrientation {
    pub fn as_arg(self) -> Option<&'static str> {
        match self {
            Self::Auto => None,
            Self::Deg0 => Some("0"),
            Self::Deg90 => Some("90"),
            Self::Deg180 => Some("180"),
            Self::Deg270 => Some("270"),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
pub struct ScrcpySettings {
    // Controls
    pub gamepad_mode: GamepadMode,
    pub keyboard_mode: InputMode,
    pub mouse_mode: InputMode,

    // Video
    pub video_enabled: bool,
    pub video_bitrate_mbps: u32,
    pub video_codec: VideoCodec,
    pub video_encoder: String,
    pub max_size: u32,
    pub max_fps: u32,
    pub video_buffer_ms: u32,
    pub render_driver: RenderDriver,

    // Audio / Voice
    pub audio_enabled: bool,
    pub audio_bitrate_kbps: u32,
    pub audio_codec: AudioCodec,
    pub audio_source: AudioSource,
    pub audio_encoder: String,
    pub audio_buffer_ms: u32,
    pub audio_dup: bool,

    // Wi-Fi mode
    pub wifi_enabled: bool,
    pub wifi_address: String,

    // Display, window & behavior
    pub keep_awake: bool,
    pub turn_screen_off: bool,
    pub power_off_on_close: bool,
    pub fullscreen: bool,
    pub always_on_top: bool,
    pub borderless: bool,
    pub show_touches: bool,
    pub no_clipboard_autosync: bool,
    pub kill_adb_on_close: bool,
    pub orientation: DisplayOrientation,
    pub extra_args: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScrcpyPreset {
    GachaAction,
    Competitive,
    StoryCinematic,
    WatchingVideos,
    ChillLowHeat,
}

impl ScrcpyPreset {
    pub const ALL: &'static [Self] = &[
        Self::GachaAction,
        Self::Competitive,
        Self::StoryCinematic,
        Self::WatchingVideos,
        Self::ChillLowHeat,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::GachaAction => "Gacha / Action",
            Self::Competitive => "Competitive",
            Self::StoryCinematic => "Story / Cinematic",
            Self::WatchingVideos => "Watching Videos",
            Self::ChillLowHeat => "Chill / Low-Heat",
        }
    }

    pub fn summary(self) -> &'static str {
        match self {
            Self::GachaAction => "Best for Silver Palace, Zenless Zone Zero & action RPGs: 20M H.265, Native, 60 FPS, 192K Opus, 0 ms latency.",
            Self::Competitive => "Lowest latency & smoothest motion: 12M H.264, 1080p, 120 FPS, 128K Opus, 0 ms buffer.",
            Self::StoryCinematic => "Sharpest visuals & rich audio: 30M H.265, Native, 60 FPS, 256K Opus, 0 ms buffer.",
            Self::WatchingVideos => "Smooth playback with zero stutter: 16M H.265, Native, 60 FPS, 256K Opus, 30/50 ms buffer, Gamepad Off.",
            Self::ChillLowHeat => "Saves battery & keeps phone cool: 8M H.264, 720p, 60 FPS, 128K Opus, phone screen off.",
        }
    }
}

impl ScrcpySettings {
    pub fn from_preset(preset: ScrcpyPreset) -> Self {
        let base = Self {
            gamepad_mode: GamepadMode::Uhid,
            keyboard_mode: InputMode::Sdk,
            mouse_mode: InputMode::Sdk,
            video_enabled: true,
            video_encoder: String::new(),
            render_driver: RenderDriver::Auto,
            audio_enabled: true,
            audio_codec: AudioCodec::Opus,
            audio_source: AudioSource::Output,
            audio_encoder: String::new(),
            audio_dup: false,
            wifi_enabled: false,
            wifi_address: String::new(),
            keep_awake: true,
            turn_screen_off: false,
            power_off_on_close: false,
            fullscreen: false,
            always_on_top: false,
            borderless: false,
            show_touches: false,
            no_clipboard_autosync: false,
            kill_adb_on_close: false,
            orientation: DisplayOrientation::Auto,
            extra_args: String::new(),
            video_bitrate_mbps: 20,
            video_codec: VideoCodec::H265,
            max_size: 0,
            max_fps: 60,
            video_buffer_ms: 0,
            audio_bitrate_kbps: 192,
            audio_buffer_ms: 0,
        };

        match preset {
            ScrcpyPreset::GachaAction => base,
            ScrcpyPreset::Competitive => Self {
                video_bitrate_mbps: 12,
                video_codec: VideoCodec::H264,
                max_size: 1920,
                max_fps: 120,
                audio_bitrate_kbps: 128,
                ..base
            },
            ScrcpyPreset::StoryCinematic => Self {
                video_bitrate_mbps: 30,
                video_codec: VideoCodec::H265,
                max_size: 0,
                max_fps: 60,
                audio_bitrate_kbps: 256,
                ..base
            },
            ScrcpyPreset::WatchingVideos => Self {
                gamepad_mode: GamepadMode::Disabled,
                video_bitrate_mbps: 16,
                video_codec: VideoCodec::H265,
                max_size: 0,
                max_fps: 60,
                video_buffer_ms: 30,
                audio_bitrate_kbps: 256,
                audio_buffer_ms: 50,
                ..base
            },
            ScrcpyPreset::ChillLowHeat => Self {
                video_bitrate_mbps: 8,
                video_codec: VideoCodec::H264,
                max_size: 1280,
                max_fps: 60,
                audio_bitrate_kbps: 128,
                turn_screen_off: true,
                ..base
            },
        }
    }

    pub fn matching_preset(&self) -> Option<ScrcpyPreset> {
        ScrcpyPreset::ALL.iter().copied().find(|&p| {
            let t = Self::from_preset(p);
            self.gamepad_mode == t.gamepad_mode
                && self.video_bitrate_mbps == t.video_bitrate_mbps
                && self.video_codec == t.video_codec
                && self.max_size == t.max_size
                && self.max_fps == t.max_fps
                && self.video_buffer_ms == t.video_buffer_ms
                && self.audio_bitrate_kbps == t.audio_bitrate_kbps
                && self.audio_codec == t.audio_codec
                && self.audio_buffer_ms == t.audio_buffer_ms
                && self.turn_screen_off == t.turn_screen_off
        })
    }
}

impl Default for ScrcpySettings {
    fn default() -> Self {
        Self::from_preset(ScrcpyPreset::GachaAction)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
pub struct AppSettings {
    pub deadzone: DeadzoneSettings,
    pub scrcpy: ScrcpySettings,
    pub selected_device_instance_path: Option<String>,
    pub selected_x_input_slot: u32,
    pub polling_rate_hz: u32,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            deadzone: DeadzoneSettings::default(),
            scrcpy: ScrcpySettings::default(),
            selected_device_instance_path: None,
            selected_x_input_slot: 0,
            polling_rate_hz: 250,
        }
    }
}

pub struct SettingsStore {
    pub path: PathBuf,
    pub legacy_path: PathBuf,
    pub migrated_from_legacy: bool,
}

impl SettingsStore {
    pub fn default_locations() -> Self {
        let local_app_data = std::env::var("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|_| PathBuf::from("."));
        Self {
            path: local_app_data.join("NepiDriftBridge").join("settings.json"),
            legacy_path: local_app_data.join("WindowsControllerBridge").join("settings.json"),
            migrated_from_legacy: false,
        }
    }

    #[cfg(test)]
    pub fn with_paths(path: PathBuf, legacy_path: PathBuf) -> Self {
        Self {
            path,
            legacy_path,
            migrated_from_legacy: false,
        }
    }

    pub fn load(&mut self) -> AppSettings {
        if !self.path.exists() && self.legacy_path.exists() {
            if let Some(parent) = self.path.parent() {
                let _ = fs::create_dir_all(parent);
            }
            if fs::copy(&self.legacy_path, &self.path).is_ok() {
                self.migrated_from_legacy = true;
            }
        }

        let mut settings = read_json(&self.path).unwrap_or_default();
        settings.polling_rate_hz = settings.polling_rate_hz.clamp(125, 500);
        settings.selected_x_input_slot = settings.selected_x_input_slot.min(3);
        settings.scrcpy.video_bitrate_mbps = settings.scrcpy.video_bitrate_mbps.clamp(1, 100);
        settings.scrcpy.audio_bitrate_kbps = settings.scrcpy.audio_bitrate_kbps.clamp(32, 512);
        settings
    }

    pub fn save(&self, settings: &AppSettings) -> Result<(), String> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("Failed to create settings directory: {e}"))?;
        }
        let json = serde_json::to_string_pretty(settings)
            .map_err(|e| format!("Failed to serialize settings: {e}"))?;
        let tmp = self.path.with_extension("json.tmp");
        fs::write(&tmp, json).map_err(|e| format!("Failed to write settings temp file: {e}"))?;
        fs::rename(&tmp, &self.path).map_err(|e| format!("Failed to save settings: {e}"))?;
        Ok(())
    }
}

fn read_json(path: &Path) -> Option<AppSettings> {
    let text = fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migrates_legacy_settings_and_keeps_backup() {
        let base = std::env::temp_dir().join(format!("nepi_rs_settings_{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let legacy = base.join("WindowsControllerBridge").join("settings.json");
        let current = base.join("NepiDriftBridge").join("settings.json");
        fs::create_dir_all(legacy.parent().unwrap()).unwrap();
        let orig = AppSettings {
            polling_rate_hz: 333,
            selected_x_input_slot: 1,
            ..Default::default()
        };
        let legacy_store = SettingsStore::with_paths(legacy.clone(), base.join("none.json"));
        legacy_store.save(&orig).unwrap();

        let mut new_store = SettingsStore::with_paths(current.clone(), legacy.clone());
        let loaded = new_store.load();
        assert!(new_store.migrated_from_legacy);
        assert!(legacy.exists());
        assert!(current.exists());
        assert_eq!(loaded.polling_rate_hz, 333);
        assert_eq!(loaded.selected_x_input_slot, 1);
        assert_eq!(loaded.scrcpy.gamepad_mode, GamepadMode::Uhid);
        assert_eq!(loaded.scrcpy.keyboard_mode, InputMode::Sdk);
        assert_eq!(loaded.scrcpy.mouse_mode, InputMode::Sdk);
        assert_eq!(loaded.scrcpy.video_bitrate_mbps, 20);
        assert_eq!(loaded.scrcpy.video_codec, VideoCodec::H265);
        assert_eq!(loaded.scrcpy.max_fps, 60);
        assert_eq!(loaded.scrcpy.audio_bitrate_kbps, 192);
        assert_eq!(loaded.scrcpy.matching_preset(), Some(ScrcpyPreset::GachaAction));

        let comp = ScrcpySettings::from_preset(ScrcpyPreset::Competitive);
        assert_eq!(comp.video_bitrate_mbps, 12);
        assert_eq!(comp.video_codec, VideoCodec::H264);
        assert_eq!(comp.max_fps, 120);

        let vid = ScrcpySettings::from_preset(ScrcpyPreset::WatchingVideos);
        assert_eq!(vid.gamepad_mode, GamepadMode::Disabled);
        assert_eq!(vid.video_buffer_ms, 30);
        assert_eq!(vid.audio_buffer_ms, 50);

        let chill = ScrcpySettings::from_preset(ScrcpyPreset::ChillLowHeat);
        assert!(chill.turn_screen_off);
        assert_eq!(chill.max_size, 1280);

        let _ = fs::remove_dir_all(&base);
    }
}
