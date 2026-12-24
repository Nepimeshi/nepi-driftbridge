use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use crate::deadzone::{process_state, ControllerState, DeadzoneSettings};
use crate::devices::{is_virtual_device_id, is_virtual_xbox360_present, resolve_usb_parent_path, ControllerDevice};
use crate::hidhide::HidHideService;
use crate::virtual_pad::{ViGEmBackend, VirtualControllerBackend};
use crate::xinput::{PhysicalControllerInput, XInputReader};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LifecycleState {
    #[default]
    Stopped,
    Initializing,
    ControllerConnected,
    VirtualCreated,
    OriginalHidden,
    Active,
    ErrorRecoveryRequired,
}

impl LifecycleState {
    pub fn label(self) -> &'static str {
        match self {
            Self::Stopped => "Ready to start",
            Self::Initializing => "Starting...",
            Self::ControllerConnected => "Controller found",
            Self::VirtualCreated => "Virtual pad created",
            Self::OriginalHidden => "Hiding original pad",
            Self::Active => "Running & protecting",
            Self::ErrorRecoveryRequired => "Needs attention",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StageState {
    #[default]
    Idle,
    Active,
    Ok,
    Failed,
}

#[derive(Debug, Clone, Default)]
pub struct BridgeSnapshot {
    pub is_running: bool,
    pub lifecycle: LifecycleState,
    pub stage_physical: StageState,
    pub stage_capture: StageState,
    pub stage_deadzone: StageState,
    pub stage_virtual: StageState,
    pub stage_hidhide: StageState,
    pub physical_connected: bool,
    pub virtual_created: bool,
    pub hidhide_active: bool,
    pub measured_hz: f64,
    pub message: String,
    pub last_error: Option<String>,
    pub physical_state: ControllerState,
    pub virtual_state: ControllerState,
    pub logs: Vec<String>,
}

pub struct ControllerBridge {
    shared: Arc<Mutex<BridgeSnapshot>>,
    deadzone: Arc<Mutex<DeadzoneSettings>>,
    stop_flag: Arc<AtomicBool>,
    polling_hz: Arc<AtomicU32>,
    hidhide: Arc<HidHideService>,
    worker: Option<JoinHandle<()>>,
    prev_cloak_state: Option<bool>,
    hidhide_engaged: bool,
}

impl Default for ControllerBridge {
    fn default() -> Self {
        Self::new()
    }
}

impl ControllerBridge {
    pub fn new() -> Self {
        Self {
            shared: Arc::new(Mutex::new(BridgeSnapshot {
                message: "Plug in your controller and click Start.".into(),
                ..Default::default()
            })),
            deadzone: Arc::new(Mutex::new(DeadzoneSettings::default())),
            stop_flag: Arc::new(AtomicBool::new(false)),
            polling_hz: Arc::new(AtomicU32::new(250)),
            hidhide: Arc::new(HidHideService::new()),
            worker: None,
            prev_cloak_state: None,
            hidhide_engaged: false,
        }
    }

    pub fn hidhide(&self) -> Arc<HidHideService> {
        Arc::clone(&self.hidhide)
    }

    pub fn snapshot(&self) -> BridgeSnapshot {
        self.shared.lock().unwrap().clone()
    }

    pub fn is_running(&self) -> bool {
        self.worker.is_some() && !self.stop_flag.load(Ordering::Relaxed)
    }

    pub fn update_deadzone(&self, settings: DeadzoneSettings) {
        *self.deadzone.lock().unwrap() = settings;
    }

    pub fn update_polling_hz(&self, hz: u32) {
        self.polling_hz.store(hz.clamp(125, 500), Ordering::Relaxed);
    }

    pub fn log(&self, line: &str) {
        let mut s = self.shared.lock().unwrap();
        s.logs.insert(0, format!("[{}] {}", short_time(), line));
        if s.logs.len() > 150 {
            s.logs.truncate(150);
        }
    }

    pub fn start(&mut self, device: Option<&ControllerDevice>, fallback_slot: u32, dz: DeadzoneSettings, hz: u32) -> Result<(), String> {
        if self.worker.is_some() {
            return Ok(());
        }

        self.update_deadzone(dz);
        self.update_polling_hz(hz);
        self.stop_flag.store(false, Ordering::SeqCst);
        self.prev_cloak_state = None;
        self.hidhide_engaged = false;

        let slot = device.and_then(|d| d.xinput_slot).unwrap_or(fallback_slot.min(3));
        let hid_path = device.map(|d| d.instance_path.clone());
        let usb_parent = device
            .and_then(|d| d.usb_parent_path.clone())
            .or_else(|| hid_path.as_deref().and_then(resolve_usb_parent_path));

        let input = XInputReader;
        let mut backend = ViGEmBackend::default();

        let rollback_err = |this: &mut Self, backend: &mut ViGEmBackend, err: String| -> Result<(), String> {
            this.log(&format!("Startup failed: {err}. Restoring controller visibility..."));
            backend.disconnect();
            if this.hidhide_engaged || this.hidhide.session_hidden_count() > 0 {
                this.hidhide.unhide_session_devices();
                if let Some(prev) = this.prev_cloak_state {
                    let _ = this.hidhide.set_cloaking(prev);
                } else {
                    let _ = this.hidhide.set_cloaking(false);
                }
            }
            this.hidhide_engaged = false;
            this.prev_cloak_state = None;
            let mut s = this.shared.lock().unwrap();
            s.is_running = false;
            s.virtual_created = false;
            s.hidhide_active = false;
            s.lifecycle = LifecycleState::ErrorRecoveryRequired;
            s.last_error = Some(err.clone());
            s.message = "Could not start — your controller is still visible.".into();
            Err(err)
        };

        // 1. Detect physical controller
        {
            let mut s = self.shared.lock().unwrap();
            s.last_error = None;
            s.lifecycle = LifecycleState::Initializing;
            s.stage_physical = StageState::Active;
            s.message = "1/5 Looking for your controller...".into();
        }
        if input.try_get_state(slot).is_none() {
            return rollback_err(self, &mut backend, format!("No Xbox controller found on slot {slot}. Plug it in and press any button."));
        }
        {
            let mut s = self.shared.lock().unwrap();
            s.physical_connected = true;
            s.lifecycle = LifecycleState::ControllerConnected;
            s.stage_physical = StageState::Ok;
            s.stage_virtual = StageState::Active;
            s.message = "2/5 Creating drift-free virtual Xbox 360 controller...".into();
        }
        self.log(&format!("Physical controller detected on slot {slot}."));

        // 2-4. Connect ViGEmBus, create virtual Xbox 360 controller, verify Windows sees it
        if let Err(e) = backend.connect_and_create() {
            return rollback_err(self, &mut backend, e);
        }
        let mut verified = false;
        for _ in 0..15 {
            if is_virtual_xbox360_present(&input) {
                verified = true;
                break;
            }
            thread::sleep(Duration::from_millis(80));
        }
        if !verified {
            return rollback_err(self, &mut backend, "Windows did not recognize the virtual Xbox 360 controller.".into());
        }
        {
            let mut s = self.shared.lock().unwrap();
            s.virtual_created = true;
            s.lifecycle = LifecycleState::VirtualCreated;
            s.stage_virtual = StageState::Ok;
            s.stage_hidhide = StageState::Active;
            s.message = "3/5 Hiding original controller to prevent double input...".into();
        }
        self.log("Virtual Xbox 360 controller verified in Windows.");

        // 5-9. Register, verify whitelist, hide physical HID + USB parent, enable cloaking
        if !self.hidhide.is_available() {
            return rollback_err(self, &mut backend, "HidHideCLI.exe was not found. Open Drivers to install HidHide.".into());
        }
        let exe_path = std::env::current_exe()
            .map_err(|e| format!("Failed to locate executable path: {e}"))?
            .to_string_lossy()
            .into_owned();

        if let Err(e) = self.hidhide.register_app(&exe_path) {
            return rollback_err(self, &mut backend, format!("HidHide registration failed: {e}"));
        }
        match self.hidhide.is_app_whitelisted(&exe_path) {
            Ok(true) => {}
            Ok(false) => return rollback_err(self, &mut backend, "HidHide did not confirm app authorization.".into()),
            Err(e) => return rollback_err(self, &mut backend, format!("HidHide verification failed: {e}")),
        }

        let mut targets = Vec::new();
        if let Some(ref h) = hid_path {
            if !is_virtual_device_id(h) && !h.to_ascii_uppercase().starts_with("XINPUT\\") {
                targets.push(h.clone());
            }
        }
        if let Some(ref u) = usb_parent {
            if !is_virtual_device_id(u) {
                targets.push(u.clone());
            }
        }
        if targets.is_empty() {
            return rollback_err(self, &mut backend, "Could not find a hideable HID or USB device path for this controller.".into());
        }
        if let Err(e) = self.hidhide.hide_devices(&targets) {
            return rollback_err(self, &mut backend, format!("Failed hiding physical controller: {e}"));
        }
        let prev_cloak = match self.hidhide.get_cloak_state() {
            Ok(v) => v,
            Err(e) => return rollback_err(self, &mut backend, format!("Could not read HidHide state: {e}")),
        };
        self.prev_cloak_state = Some(prev_cloak);
        if let Err(e) = self.hidhide.set_cloaking(true) {
            return rollback_err(self, &mut backend, format!("Could not enable HidHide cloaking: {e}"));
        }
        self.hidhide_engaged = true;
        {
            let mut s = self.shared.lock().unwrap();
            s.hidhide_active = true;
            s.lifecycle = LifecycleState::OriginalHidden;
            s.stage_hidhide = StageState::Ok;
            s.stage_capture = StageState::Active;
            s.message = "4/5 Checking that input still arrives cleanly...".into();
        }
        self.log(&format!("HidHide active (previous cloak state: {}).", if prev_cloak { "ON" } else { "OFF" }));

        // 10. Verify we can still read physical input after hiding
        let mut readable = false;
        for _ in 0..15 {
            if input.try_get_state(slot).is_some() {
                readable = true;
                break;
            }
            thread::sleep(Duration::from_millis(50));
        }
        if !readable {
            return rollback_err(self, &mut backend, "Input stopped after hiding physical controller. Rolled back safely.".into());
        }

        // 11-12. Spawn polling thread & mark ACTIVE
        let shared = Arc::clone(&self.shared);
        let deadzone = Arc::clone(&self.deadzone);
        let stop_flag = Arc::clone(&self.stop_flag);
        let polling_hz = Arc::clone(&self.polling_hz);

        let handle = thread::Builder::new()
            .name("NepiDriftBridgePolling".into())
            .spawn(move || {
                let reader = XInputReader;
                let mut hz_start = Instant::now();
                let mut count = 0u64;
                let mut was_connected = true;

                while !stop_flag.load(Ordering::Relaxed) {
                    let loop_start = Instant::now();
                    let target_hz = polling_hz.load(Ordering::Relaxed).clamp(125, 500) as f64;
                    let frame = Duration::from_secs_f64(1.0 / target_hz);

                    if let Some(raw) = reader.try_get_state(slot) {
                        was_connected = true;
                        let dz = deadzone.lock().unwrap().clone();
                        let out = process_state(raw, &dz);
                        let _ = backend.submit_state(out);
                        if let Ok(mut s) = shared.lock() {
                            s.physical_connected = true;
                            s.physical_state = raw;
                            s.virtual_state = out;
                        }
                    } else {
                        if was_connected {
                            was_connected = false;
                            if let Ok(mut s) = shared.lock() {
                                s.logs.insert(0, format!("[{}] Controller disconnected — sending neutral state.", short_time()));
                            }
                        }
                        let _ = backend.send_neutral();
                        if let Ok(mut s) = shared.lock() {
                            s.physical_connected = false;
                            s.physical_state = ControllerState::NEUTRAL;
                            s.virtual_state = ControllerState::NEUTRAL;
                        }
                    }

                    count += 1;
                    if hz_start.elapsed() >= Duration::from_millis(500) {
                        let hz_measured = (count as f64) / hz_start.elapsed().as_secs_f64();
                        if let Ok(mut s) = shared.lock() {
                            s.measured_hz = hz_measured;
                        }
                        count = 0;
                        hz_start = Instant::now();
                    }

                    let elapsed = loop_start.elapsed();
                    if elapsed < frame {
                        thread::sleep(frame - elapsed);
                    }
                }

                let _ = backend.send_neutral();
                backend.disconnect();
            })
            .map_err(|e| format!("Failed starting polling thread: {e}"))?;

        self.worker = Some(handle);
        {
            let mut s = self.shared.lock().unwrap();
            s.is_running = true;
            s.lifecycle = LifecycleState::Active;
            s.stage_capture = StageState::Ok;
            s.stage_deadzone = StageState::Ok;
            s.message = "Stick drift protection is ON. You can play now!".into();
        }
        self.log("Bridge is ACTIVE.");
        Ok(())
    }

    pub fn stop(&mut self) {
        self.stop_flag.store(true, Ordering::SeqCst);
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }

        if self.hidhide_engaged || self.hidhide.session_hidden_count() > 0 || self.prev_cloak_state.is_some() {
            self.hidhide.unhide_session_devices();
            let restore = self.prev_cloak_state.unwrap_or(false);
            let _ = self.hidhide.set_cloaking(restore);
            self.log(&format!("Restored controller visibility and previous cloak state ({}).", if restore { "ON" } else { "OFF" }));
        }

        self.hidhide_engaged = false;
        self.prev_cloak_state = None;

        let mut s = self.shared.lock().unwrap();
        s.is_running = false;
        s.virtual_created = false;
        s.hidhide_active = false;
        s.measured_hz = 0.0;
        s.lifecycle = LifecycleState::Stopped;
        s.stage_physical = StageState::Idle;
        s.stage_capture = StageState::Idle;
        s.stage_deadzone = StageState::Idle;
        s.stage_virtual = StageState::Idle;
        s.stage_hidhide = StageState::Idle;
        s.virtual_state = ControllerState::NEUTRAL;
        s.message = "Bridge stopped. Original controller is visible.".into();
    }

    pub fn emergency_recover(&mut self) -> Result<(), String> {
        self.stop_flag.store(true, Ordering::SeqCst);
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
        let res = self.hidhide.emergency_recover();
        self.hidhide_engaged = false;
        self.prev_cloak_state = None;
        let mut s = self.shared.lock().unwrap();
        s.is_running = false;
        s.virtual_created = false;
        s.hidhide_active = false;
        s.lifecycle = LifecycleState::Stopped;
        s.last_error = None;
        s.stage_physical = StageState::Idle;
        s.stage_capture = StageState::Idle;
        s.stage_deadzone = StageState::Idle;
        s.stage_virtual = StageState::Idle;
        s.stage_hidhide = StageState::Idle;
        s.message = "Emergency recovery finished — your controller is visible again.".into();
        self.log("Emergency recovery executed (--cloak-off).");
        res
    }
}

impl Drop for ControllerBridge {
    fn drop(&mut self) {
        if self.worker.is_some() || self.hidhide_engaged {
            self.stop();
        }
    }
}

fn short_time() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let h = (secs / 3600) % 24;
    let m = (secs / 60) % 60;
    let s = secs % 60;
    format!("{h:02}:{m:02}:{s:02}")
}
