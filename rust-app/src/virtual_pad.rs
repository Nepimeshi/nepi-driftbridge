use crate::deadzone::ControllerState;
use vigem_client::{Client, TargetId, XButtons, XGamepad, Xbox360Wired};

/// Pluggable trait so ViGEmBus can be replaced by a future maintained driver backend.
pub trait VirtualControllerBackend: Send {
    fn backend_name(&self) -> &'static str;
    fn is_created(&self) -> bool;
    fn connect_and_create(&mut self) -> Result<(), String>;
    fn submit_state(&mut self, state: ControllerState) -> Result<(), String>;
    fn send_neutral(&mut self) -> Result<(), String>;
    fn disconnect(&mut self);
}

pub struct ViGEmBackend {
    target: Option<Xbox360Wired<Client>>,
}

impl Default for ViGEmBackend {
    fn default() -> Self {
        Self { target: None }
    }
}

impl VirtualControllerBackend for ViGEmBackend {
    fn backend_name(&self) -> &'static str {
        "ViGEmBus (Xbox 360)"
    }

    fn is_created(&self) -> bool {
        self.target.is_some()
    }

    fn connect_and_create(&mut self) -> Result<(), String> {
        if self.target.is_some() {
            return Ok(());
        }

        let client = Client::connect()
            .map_err(|e| format!("Could not connect to ViGEmBus driver: {e:?}. Check the Drivers page."))?;
        let mut target = Xbox360Wired::new(client, TargetId::XBOX360_WIRED);
        target
            .plugin()
            .map_err(|e| format!("Could not create virtual Xbox 360 controller: {e:?}"))?;
        let _ = target.wait_ready();
        let _ = target.update(&XGamepad::default());
        self.target = Some(target);
        Ok(())
    }

    fn submit_state(&mut self, state: ControllerState) -> Result<(), String> {
        let target = match self.target.as_mut() {
            Some(t) => t,
            None => return Ok(()),
        };

        let report = XGamepad {
            buttons: XButtons(state.buttons),
            left_trigger: state.left_trigger,
            right_trigger: state.right_trigger,
            thumb_lx: state.left_x,
            thumb_ly: state.left_y,
            thumb_rx: state.right_x,
            thumb_ry: state.right_y,
        };

        target
            .update(&report)
            .map_err(|e| format!("Failed updating virtual controller: {e:?}"))
    }

    fn send_neutral(&mut self) -> Result<(), String> {
        let target = match self.target.as_mut() {
            Some(t) => t,
            None => return Ok(()),
        };
        target
            .update(&XGamepad::default())
            .map_err(|e| format!("Failed sending neutral state: {e:?}"))
    }

    fn disconnect(&mut self) {
        if let Some(mut target) = self.target.take() {
            let _ = target.update(&XGamepad::default());
            let _ = target.unplug();
        }
    }
}

impl Drop for ViGEmBackend {
    fn drop(&mut self) {
        self.disconnect();
    }
}
