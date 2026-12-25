use std::fs;
use std::path::{Path, PathBuf};
use serde::{Deserialize, Serialize};
use crate::deadzone::DeadzoneSettings;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum GamepadMode {
    #[default]
    Uhid,
    Disabled,
}

impl GamepadMode {
    pub fn as_arg(self) -> &'static str {
        match self {
            Self::Uhid => "uhid",
            Self::Disabled => "disabled",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum InputMode {
    #[default]
    Sdk,
    Uhid,
    Disabled,
}

impl InputMode {
    pub fn as_arg(self) -> &'static str {
        match self {
            Self::Sdk => "sdk",
            Self::Uhid => "uhid",
            Self::Disabled => "disabled",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
pub struct ScrcpySettings {
    pub gamepad_mode: GamepadMode,
    pub keyboard_mode: InputMode,
    pub mouse_mode: InputMode,
    pub turn_screen_off: bool,
    pub keep_awake: bool,
}

impl Default for ScrcpySettings {
    fn default() -> Self {
        Self {
            gamepad_mode: GamepadMode::Uhid,
            keyboard_mode: InputMode::Sdk,
            mouse_mode: InputMode::Sdk,
            turn_screen_off: false,
            keep_awake: true,
        }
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

        let _ = fs::remove_dir_all(&base);
    }
}
