use serde::{Deserialize, Serialize};

pub mod buttons {
    pub const DPAD_UP: u16 = 0x0001;
    pub const DPAD_DOWN: u16 = 0x0002;
    pub const DPAD_LEFT: u16 = 0x0004;
    pub const DPAD_RIGHT: u16 = 0x0008;
    pub const START: u16 = 0x0010;
    pub const BACK: u16 = 0x0020;
    pub const LEFT_THUMB: u16 = 0x0040;
    pub const RIGHT_THUMB: u16 = 0x0080;
    pub const LEFT_SHOULDER: u16 = 0x0100;
    pub const RIGHT_SHOULDER: u16 = 0x0200;
    pub const A: u16 = 0x1000;
    pub const B: u16 = 0x2000;
    pub const X: u16 = 0x4000;
    pub const Y: u16 = 0x8000;

    pub const ALL: &[(u16, &str)] = &[
        (A, "A"),
        (B, "B"),
        (X, "X"),
        (Y, "Y"),
        (LEFT_SHOULDER, "LB"),
        (RIGHT_SHOULDER, "RB"),
        (BACK, "Back"),
        (START, "Start"),
        (LEFT_THUMB, "L3"),
        (RIGHT_THUMB, "R3"),
        (DPAD_UP, "D-Up"),
        (DPAD_DOWN, "D-Down"),
        (DPAD_LEFT, "D-Left"),
        (DPAD_RIGHT, "D-Right"),
    ];
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ControllerState {
    pub connected: bool,
    pub packet_number: u32,
    pub buttons: u16,
    pub left_trigger: u8,
    pub right_trigger: u8,
    pub left_x: i16,
    pub left_y: i16,
    pub right_x: i16,
    pub right_y: i16,
}

impl ControllerState {
    pub const NEUTRAL: Self = Self {
        connected: false,
        packet_number: 0,
        buttons: 0,
        left_trigger: 0,
        right_trigger: 0,
        left_x: 0,
        left_y: 0,
        right_x: 0,
        right_y: 0,
    };

    pub fn has_button(&self, flag: u16) -> bool {
        (self.buttons & flag) == flag
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum DeadzoneMode {
    #[default]
    Radial,
    Independent,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
pub struct DeadzoneSettings {
    pub left_stick_deadzone_percent: f64,
    pub right_stick_deadzone_percent: f64,
    pub left_trigger_deadzone_percent: f64,
    pub right_trigger_deadzone_percent: f64,
    pub mode: DeadzoneMode,
    pub left_stick_deadzone_x_percent: f64,
    pub left_stick_deadzone_y_percent: f64,
    pub right_stick_deadzone_x_percent: f64,
    pub right_stick_deadzone_y_percent: f64,
    pub anti_deadzone_enabled: bool,
    pub anti_deadzone_percent: f64,
    pub sensitivity_percent: f64,
}

impl Default for DeadzoneSettings {
    fn default() -> Self {
        Self {
            left_stick_deadzone_percent: 10.0,
            right_stick_deadzone_percent: 0.0,
            left_trigger_deadzone_percent: 0.0,
            right_trigger_deadzone_percent: 0.0,
            mode: DeadzoneMode::Radial,
            left_stick_deadzone_x_percent: 10.0,
            left_stick_deadzone_y_percent: 10.0,
            right_stick_deadzone_x_percent: 0.0,
            right_stick_deadzone_y_percent: 0.0,
            anti_deadzone_enabled: false,
            anti_deadzone_percent: 0.0,
            sensitivity_percent: 100.0,
        }
    }
}

pub fn normalize_axis(value: i16) -> f64 {
    if value < 0 {
        (value as f64) / 32768.0
    } else {
        (value as f64) / 32767.0
    }
}

pub fn denormalize_axis(normalized: f64) -> i16 {
    let clamped = normalized.clamp(-1.0, 1.0);
    if clamped < 0.0 {
        (clamped * 32768.0).round().clamp(i16::MIN as f64, i16::MAX as f64) as i16
    } else {
        (clamped * 32767.0).round().clamp(i16::MIN as f64, i16::MAX as f64) as i16
    }
}

pub fn stick_magnitude_percent(x: i16, y: i16) -> f64 {
    let nx = normalize_axis(x);
    let ny = normalize_axis(y);
    ((nx * nx + ny * ny).sqrt() * 100.0).min(100.0)
}

fn apply_single_axis(value: f64, deadzone_percent: f64, sensitivity: f64, anti_dz: f64) -> f64 {
    let dz = deadzone_percent.clamp(0.0, 30.0) / 100.0;
    let abs = value.abs();
    if abs <= dz {
        return 0.0;
    }

    let mut rescaled = if dz <= 0.0 {
        abs.min(1.0)
    } else {
        (abs.min(1.0) - dz) / (1.0 - dz)
    };

    rescaled *= sensitivity;
    if anti_dz > 0.0 && rescaled > 0.0 {
        rescaled = anti_dz + rescaled * (1.0 - anti_dz);
    }

    rescaled.clamp(0.0, 1.0).copysign(value)
}

#[allow(clippy::too_many_arguments)]
pub fn apply_stick_deadzone(
    raw_x: i16,
    raw_y: i16,
    radial_percent: f64,
    indep_x_percent: f64,
    indep_y_percent: f64,
    mode: DeadzoneMode,
    sensitivity_percent: f64,
    anti_deadzone_enabled: bool,
    anti_deadzone_percent: f64,
) -> (i16, i16) {
    let sensitivity = sensitivity_percent.clamp(10.0, 300.0) / 100.0;
    let anti_dz = if anti_deadzone_enabled {
        anti_deadzone_percent.clamp(0.0, 30.0) / 100.0
    } else {
        0.0
    };

    if mode == DeadzoneMode::Independent {
        let nx = apply_single_axis(normalize_axis(raw_x), indep_x_percent, sensitivity, anti_dz);
        let ny = apply_single_axis(normalize_axis(raw_y), indep_y_percent, sensitivity, anti_dz);
        return (denormalize_axis(nx), denormalize_axis(ny));
    }

    let x = normalize_axis(raw_x);
    let y = normalize_axis(raw_y);
    let dz = radial_percent.clamp(0.0, 30.0) / 100.0;
    let mag = (x * x + y * y).sqrt();

    if mag <= dz || mag == 0.0 {
        return (0, 0);
    }

    let dir_x = x / mag;
    let dir_y = y / mag;

    let mut rescaled = if dz <= 0.0 {
        mag.min(1.0)
    } else {
        (mag.min(1.0) - dz) / (1.0 - dz)
    };

    rescaled *= sensitivity;
    if anti_dz > 0.0 && rescaled > 0.0 {
        rescaled = anti_dz + rescaled * (1.0 - anti_dz);
    }
    rescaled = rescaled.clamp(0.0, 1.0);

    (denormalize_axis(dir_x * rescaled), denormalize_axis(dir_y * rescaled))
}

pub fn apply_trigger_deadzone(raw: u8, deadzone_percent: f64, sensitivity_percent: f64) -> u8 {
    let dz = deadzone_percent.clamp(0.0, 30.0) / 100.0;
    let sensitivity = sensitivity_percent.clamp(10.0, 300.0) / 100.0;
    let norm = (raw as f64) / 255.0;
    if norm <= dz {
        return 0;
    }

    let rescaled = if dz <= 0.0 {
        norm
    } else {
        (norm - dz) / (1.0 - dz)
    };

    (rescaled * sensitivity).clamp(0.0, 1.0).mul_add(255.0, 0.0).round().clamp(0.0, 255.0) as u8
}

pub fn process_state(input: ControllerState, settings: &DeadzoneSettings) -> ControllerState {
    if !input.connected {
        return ControllerState::NEUTRAL;
    }

    let (lx, ly) = apply_stick_deadzone(
        input.left_x,
        input.left_y,
        settings.left_stick_deadzone_percent,
        settings.left_stick_deadzone_x_percent,
        settings.left_stick_deadzone_y_percent,
        settings.mode,
        settings.sensitivity_percent,
        settings.anti_deadzone_enabled,
        settings.anti_deadzone_percent,
    );

    let (rx, ry) = apply_stick_deadzone(
        input.right_x,
        input.right_y,
        settings.right_stick_deadzone_percent,
        settings.right_stick_deadzone_x_percent,
        settings.right_stick_deadzone_y_percent,
        settings.mode,
        settings.sensitivity_percent,
        settings.anti_deadzone_enabled,
        settings.anti_deadzone_percent,
    );

    let lt = apply_trigger_deadzone(
        input.left_trigger,
        settings.left_trigger_deadzone_percent,
        settings.sensitivity_percent,
    );
    let rt = apply_trigger_deadzone(
        input.right_trigger,
        settings.right_trigger_deadzone_percent,
        settings.sensitivity_percent,
    );

    ControllerState {
        connected: true,
        packet_number: input.packet_number,
        buttons: input.buttons,
        left_trigger: lt,
        right_trigger: rt,
        left_x: lx,
        left_y: ly,
        right_x: rx,
        right_y: ry,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn radial_zero_preserves_input() {
        let (x, y) = apply_stick_deadzone(12345, -20000, 0.0, 0.0, 0.0, DeadzoneMode::Radial, 100.0, false, 0.0);
        assert!((x - 12345).abs() <= 1);
        assert!((y - -20000).abs() <= 1);
    }

    #[test]
    fn radial_inside_and_boundary_return_zero() {
        let (x, y) = apply_stick_deadzone(1966, 2293, 10.0, 0.0, 0.0, DeadzoneMode::Radial, 100.0, false, 0.0);
        assert_eq!((x, y), (0, 0));

        let (bx, by) = apply_stick_deadzone(3276, 0, 10.0, 0.0, 0.0, DeadzoneMode::Radial, 100.0, false, 0.0);
        assert_eq!((bx, by), (0, 0));
    }

    #[test]
    fn radial_just_outside_rescales_smoothly() {
        let raw = (32767.0_f64 * 0.11).ceil() as i16;
        let (x, y) = apply_stick_deadzone(raw, 0, 10.0, 0.0, 0.0, DeadzoneMode::Radial, 100.0, false, 0.0);
        assert_eq!(y, 0);
        assert!((300..=450).contains(&x), "got {x}");
    }

    #[test]
    fn radial_full_deflection_preserved() {
        assert_eq!(apply_stick_deadzone(32767, 0, 15.0, 0.0, 0.0, DeadzoneMode::Radial, 100.0, false, 0.0), (32767, 0));
        assert_eq!(apply_stick_deadzone(-32768, 0, 15.0, 0.0, 0.0, DeadzoneMode::Radial, 100.0, false, 0.0), (-32768, 0));
        assert_eq!(apply_stick_deadzone(0, 32767, 15.0, 0.0, 0.0, DeadzoneMode::Radial, 100.0, false, 0.0), (0, 32767));
        assert_eq!(apply_stick_deadzone(0, -32768, 15.0, 0.0, 0.0, DeadzoneMode::Radial, 100.0, false, 0.0), (0, -32768));
    }

    #[test]
    fn radial_diagonal_preserves_direction_and_differs_from_independent() {
        let raw_x = (32767.0 * 0.08) as i16;
        let raw_y = (32767.0 * 0.08) as i16;
        let (rx, ry) = apply_stick_deadzone(raw_x, raw_y, 10.0, 10.0, 10.0, DeadzoneMode::Radial, 100.0, false, 0.0);
        let (ix, iy) = apply_stick_deadzone(raw_x, raw_y, 10.0, 10.0, 10.0, DeadzoneMode::Independent, 100.0, false, 0.0);
        assert!(rx > 0 && ry > 0);
        assert_eq!((ix, iy), (0, 0));
    }

    #[test]
    fn negative_and_positive_symmetric() {
        let (px, py) = apply_stick_deadzone(20000, 15000, 10.0, 0.0, 0.0, DeadzoneMode::Radial, 100.0, false, 0.0);
        let (nx, ny) = apply_stick_deadzone(-20000, -15000, 10.0, 0.0, 0.0, DeadzoneMode::Radial, 100.0, false, 0.0);
        assert!((px + nx).abs() <= 3);
        assert!((py + ny).abs() <= 3);
    }

    #[test]
    fn all_14_buttons_and_independent_triggers_preserved() {
        let mut all_mask = 0u16;
        for (bit, _) in buttons::ALL {
            all_mask |= *bit;
        }
        let input = ControllerState {
            connected: true,
            packet_number: 7,
            buttons: all_mask,
            left_trigger: 20,
            right_trigger: 128,
            left_x: 0,
            left_y: 0,
            right_x: 0,
            right_y: 0,
        };
        let settings = DeadzoneSettings {
            left_trigger_deadzone_percent: 10.0,
            right_trigger_deadzone_percent: 0.0,
            ..Default::default()
        };
        let out = process_state(input, &settings);
        assert_eq!(out.buttons, all_mask);
        assert_eq!(out.left_trigger, 0);
        assert_eq!(out.right_trigger, 128);
    }

    #[test]
    fn default_settings_match_spec() {
        let d = DeadzoneSettings::default();
        assert_eq!(d.left_stick_deadzone_percent, 10.0);
        assert_eq!(d.right_stick_deadzone_percent, 0.0);
        assert_eq!(d.left_trigger_deadzone_percent, 0.0);
        assert_eq!(d.right_trigger_deadzone_percent, 0.0);
        assert_eq!(d.mode, DeadzoneMode::Radial);
        assert!(!d.anti_deadzone_enabled);
        assert_eq!(d.sensitivity_percent, 100.0);
    }
}
