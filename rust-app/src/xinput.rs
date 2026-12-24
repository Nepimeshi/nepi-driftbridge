use crate::deadzone::ControllerState;
use windows_sys::Win32::Foundation::ERROR_SUCCESS;
use windows_sys::Win32::UI::Input::XboxController::{XInputGetState, XINPUT_STATE};

pub trait PhysicalControllerInput: Send + Sync {
    fn try_get_state(&self, slot: u32) -> Option<ControllerState>;

    fn connected_slots(&self) -> Vec<u32> {
        (0..4).filter(|&s| self.try_get_state(s).is_some()).collect()
    }
}

#[derive(Default)]
pub struct XInputReader;

impl PhysicalControllerInput for XInputReader {
    fn try_get_state(&self, slot: u32) -> Option<ControllerState> {
        if slot > 3 {
            return None;
        }

        let mut state: XINPUT_STATE = unsafe { std::mem::zeroed() };
        let result = unsafe { XInputGetState(slot, &mut state) };
        if result != ERROR_SUCCESS {
            return None;
        }

        let gp = state.Gamepad;
        Some(ControllerState {
            connected: true,
            packet_number: state.dwPacketNumber,
            buttons: gp.wButtons,
            left_trigger: gp.bLeftTrigger,
            right_trigger: gp.bRightTrigger,
            left_x: gp.sThumbLX,
            left_y: gp.sThumbLY,
            right_x: gp.sThumbRX,
            right_y: gp.sThumbRY,
        })
    }
}
