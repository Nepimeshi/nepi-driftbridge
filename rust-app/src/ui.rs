use std::time::{Duration, Instant};
use eframe::egui::{self, Align, Color32, FontId, Layout, Pos2, Rect, RichText, Rounding, Sense, Stroke, Vec2};
use crate::bridge::{BridgeSnapshot, ControllerBridge, LifecycleState, StageState};
use crate::deadzone::{buttons, normalize_axis, process_state, stick_magnitude_percent, ControllerState, DeadzoneMode, DeadzoneSettings};
use crate::dependencies::{detect_all, DependencyItem};
use crate::devices::{enumerate_devices, ControllerDevice};
use crate::hidhide::HidHideStatus;
use crate::scrcpy::{AndroidPhone, DownloadStatus, PhoneState, ScrcpyInstall, ScrcpyManager};
use crate::settings::{
    AppSettings, AudioCodec, AudioSource, DisplayOrientation, GamepadMode, InputMode, RenderDriver,
    ScrcpyPreset, ScrcpySettings, SettingsStore, VideoCodec,
};
use crate::xinput::{PhysicalControllerInput, XInputReader};

// Precision Diagnostic & Hardware Repair Bench palette
// (neutral matte graphite + instrument amber + calm emerald — zero gaming navy/blue)
const BG_CANVAS: Color32 = Color32::from_rgb(22, 23, 25);
const BG_SIDEBAR: Color32 = Color32::from_rgb(28, 29, 32);
const BG_CARD: Color32 = Color32::from_rgb(34, 36, 40);
const BG_INNER: Color32 = Color32::from_rgb(24, 26, 29);
const BG_SURFACE: Color32 = Color32::from_rgb(42, 45, 50);
const BG_SURFACE_HOVER: Color32 = Color32::from_rgb(52, 56, 62);
const BORDER: Color32 = Color32::from_rgb(54, 58, 65);
const BORDER_SUBTLE: Color32 = Color32::from_rgb(42, 45, 50);

const TEXT_PRIMARY: Color32 = Color32::from_rgb(242, 243, 245);
const TEXT_SECONDARY: Color32 = Color32::from_rgb(168, 173, 182);
const TEXT_MUTED: Color32 = Color32::from_rgb(118, 124, 134);
const TEXT_ON_ACCENT: Color32 = Color32::from_rgb(24, 18, 8);

const ACCENT: Color32 = Color32::from_rgb(229, 169, 60);
const ACCENT_BRIGHT: Color32 = Color32::from_rgb(240, 188, 94);
const SUCCESS: Color32 = Color32::from_rgb(52, 179, 123);
const WARNING: Color32 = Color32::from_rgb(224, 142, 69);
const DANGER: Color32 = Color32::from_rgb(220, 85, 85);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Home,
    Phone,
    FineTune,
    Test,
    Devices,
    Drivers,
    Settings,
    About,
}

impl Page {
    pub fn from_arg(s: &str) -> Self {
        match s.to_ascii_lowercase().as_str() {
            "phone" | "scrcpy" | "play" => Self::Phone,
            "finetune" | "deadzone" | "studio" => Self::FineTune,
            "test" | "diagnostics" => Self::Test,
            "devices" | "controllers" => Self::Devices,
            "drivers" | "dependencies" => Self::Drivers,
            "settings" => Self::Settings,
            "about" => Self::About,
            _ => Self::Home,
        }
    }
}

pub struct DriftBridgeApp {
    page: Page,
    bridge: ControllerBridge,
    settings_store: SettingsStore,
    settings: AppSettings,
    physical_devices: Vec<ControllerDevice>,
    virtual_devices: Vec<ControllerDevice>,
    selected_index: usize,
    deps: Vec<DependencyItem>,
    hidhide_status: HidHideStatus,
    scrcpy_mgr: ScrcpyManager,
    scrcpy_install: Option<ScrcpyInstall>,
    phones: Vec<AndroidPhone>,
    selected_phone_idx: usize,
    phone_check_msg: Option<(String, Color32)>,
    show_phone_tutorial: bool,
    video_encoders: Vec<String>,
    audio_encoders: Vec<String>,
    wifi_pair_addr: String,
    wifi_pair_code: String,
    last_download_state: DownloadStatus,
    toast: Option<(String, Color32, Instant)>,
    last_preview_poll: Instant,
    preview_raw: ControllerState,
    preview_out: ControllerState,
    demo_mode: bool,
}

impl DriftBridgeApp {
    pub fn new(cc: &eframe::CreationContext<'_>, initial_page: Page, demo_mode: bool, open_tutorial: bool) -> Self {
        apply_theme(&cc.egui_ctx);

        let mut settings_store = SettingsStore::default_locations();
        let settings = settings_store.load();
        let bridge = ControllerBridge::new();

        let reader = XInputReader;
        let (physical_devices, virtual_devices) = enumerate_devices(&reader);
        let selected_index = settings
            .selected_device_instance_path
            .as_deref()
            .and_then(|p| physical_devices.iter().position(|d| d.instance_path.eq_ignore_ascii_case(p)))
            .unwrap_or(0);

        let deps = detect_all();
        let exe = std::env::current_exe()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        let hidhide_status = bridge.hidhide().get_status(&exe);

        if settings_store.migrated_from_legacy {
            bridge.log("Moved your old settings over automatically.");
        }
        bridge.log(&format!(
            "Found {} physical controller(s), {} virtual controller(s).",
            physical_devices.len(),
            virtual_devices.len()
        ));

        let scrcpy_mgr = ScrcpyManager::new();
        let scrcpy_install = ScrcpyManager::locate();
        let mut phones = Vec::new();
        let mut phone_check_msg = None;
        if let Some(ref install) = scrcpy_install {
            if demo_mode {
                phones.push(AndroidPhone {
                    serial: "RFCW1234567".into(),
                    model: "Galaxy S23 Ultra".into(),
                    state: PhoneState::Ready,
                });
                phone_check_msg = Some(("Phone ready! Click Play on Phone to open it.".into(), SUCCESS));
            } else if let Ok(list) = scrcpy_mgr.detect_phones(install) {
                phones = list;
            }
        }

        let mut app = Self {
            page: initial_page,
            bridge,
            settings_store,
            settings,
            physical_devices,
            virtual_devices,
            selected_index,
            deps,
            hidhide_status,
            scrcpy_mgr,
            scrcpy_install,
            phones,
            selected_phone_idx: 0,
            phone_check_msg,
            show_phone_tutorial: open_tutorial,
            video_encoders: Vec::new(),
            audio_encoders: Vec::new(),
            wifi_pair_addr: String::new(),
            wifi_pair_code: String::new(),
            last_download_state: DownloadStatus::Idle,
            toast: None,
            last_preview_poll: Instant::now() - Duration::from_secs(1),
            preview_raw: ControllerState::NEUTRAL,
            preview_out: ControllerState::NEUTRAL,
            demo_mode,
        };

        if demo_mode {
            app.preview_raw = ControllerState {
                connected: true,
                packet_number: 1,
                buttons: buttons::A | buttons::RIGHT_SHOULDER | buttons::DPAD_UP,
                left_trigger: 0,
                right_trigger: 165,
                left_x: 2100,   // ~6.4% drift inside 10% ring
                left_y: -1400,  // magnitude ~7.7% -> filtered to 0!
                right_x: 11200,
                right_y: 8600,
            };
            app.preview_out = process_state(app.preview_raw, &app.settings.deadzone);
        }

        app
    }

    fn selected_device(&self) -> Option<&ControllerDevice> {
        self.physical_devices.get(self.selected_index)
    }

    fn save_settings(&mut self) {
        self.bridge.update_deadzone(self.settings.deadzone.clone());
        self.bridge.update_polling_hz(self.settings.polling_rate_hz);
        let _ = self.settings_store.save(&self.settings);
    }

    fn refresh_devices(&mut self) {
        let prev = self.selected_device().map(|d| d.instance_path.clone());
        let reader = XInputReader;
        let (phys, virt) = enumerate_devices(&reader);
        self.physical_devices = phys;
        self.virtual_devices = virt;
        self.selected_index = prev
            .as_deref()
            .and_then(|p| self.physical_devices.iter().position(|d| d.instance_path.eq_ignore_ascii_case(p)))
            .unwrap_or(0);
        self.bridge.log(&format!("Refreshed: {} controller(s) found.", self.physical_devices.len()));
    }

    fn refresh_hidhide(&mut self) {
        let exe = std::env::current_exe()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        self.hidhide_status = self.bridge.hidhide().get_status(&exe);
    }

    fn refresh_phones(&mut self) {
        self.scrcpy_install = ScrcpyManager::locate();
        let Some(install) = self.scrcpy_install.clone() else {
            self.phones.clear();
            self.phone_check_msg = Some(("scrcpy is not installed yet. Click Download scrcpy first.".into(), WARNING));
            return;
        };

        match self.scrcpy_mgr.detect_phones(&install) {
            Ok(list) => {
                self.phones = list;
                if self.selected_phone_idx >= self.phones.len() {
                    self.selected_phone_idx = 0;
                }
                if self.phones.is_empty() {
                    self.phone_check_msg = Some(("No phone found yet. Plug in USB and follow the 3 steps below.".into(), WARNING));
                } else if self.phones.iter().any(|p| p.state == PhoneState::Ready) {
                    self.phone_check_msg = Some(("Phone connected and ready!".into(), SUCCESS));
                } else if self.phones.iter().any(|p| p.state == PhoneState::Unauthorized) {
                    self.phone_check_msg = Some(("Look at your phone screen and tap 'Allow' on the USB debugging popup.".into(), WARNING));
                } else {
                    self.phone_check_msg = Some(("Phone is offline. Unplug the USB cable and plug it back in.".into(), WARNING));
                }
            }
            Err(e) => {
                self.phone_check_msg = Some((e, DANGER));
            }
        }
    }

    fn open_phone_flow(&mut self, from_tutorial: bool) {
        self.scrcpy_install = ScrcpyManager::locate();
        let Some(install) = self.scrcpy_install.clone() else {
            self.page = Page::Phone;
            self.show_phone_tutorial = false;
            self.scrcpy_mgr.start_download();
            self.set_toast("Downloading official scrcpy from GitHub...", ACCENT);
            return;
        };

        // If Wi-Fi mode is enabled with an explicit IP:Port, allow launching directly
        // since `scrcpy --tcpip=<ip>` handles connecting automatically.
        if self.settings.scrcpy.wifi_enabled && !self.settings.scrcpy.wifi_address.trim().is_empty() {
            match self.scrcpy_mgr.launch(&install, None, &self.settings.scrcpy) {
                Ok(()) => {
                    self.show_phone_tutorial = false;
                    self.bridge.log(&format!(
                        "Opening phone over Wi-Fi ({}) via scrcpy --tcpip.",
                        self.settings.scrcpy.wifi_address.trim()
                    ));
                    self.set_toast("Connecting to your phone over Wi-Fi...", SUCCESS);
                }
                Err(e) => {
                    self.phone_check_msg = Some((e.clone(), DANGER));
                    self.set_toast(e, DANGER);
                }
            }
            return;
        }

        self.refresh_phones();
        let ready_serial = self
            .phones
            .get(self.selected_phone_idx)
            .filter(|p| p.state == PhoneState::Ready)
            .or_else(|| self.phones.iter().find(|p| p.state == PhoneState::Ready))
            .map(|p| p.serial.clone());

        if let Some(serial) = ready_serial {
            match self.scrcpy_mgr.launch(&install, Some(&serial), &self.settings.scrcpy) {
                Ok(()) => {
                    self.show_phone_tutorial = false;
                    self.bridge.log(&format!(
                        "Opened phone ({serial}) via scrcpy [gamepad={}, keyboard={}, mouse={}].",
                        self.settings.scrcpy.gamepad_mode.as_arg(),
                        self.settings.scrcpy.keyboard_mode.as_arg(),
                        self.settings.scrcpy.mouse_mode.as_arg(),
                    ));
                    self.set_toast("Phone opened! Your clean controller is ready to play.", SUCCESS);
                }
                Err(e) => {
                    self.phone_check_msg = Some((e.clone(), DANGER));
                    self.set_toast(e, DANGER);
                }
            }
        } else {
            self.page = Page::Phone;
            self.show_phone_tutorial = true;
            if from_tutorial {
                let msg = if self.phones.iter().any(|p| p.state == PhoneState::Unauthorized) {
                    "Almost there! Check your phone screen and tap 'Allow' for USB debugging, then click again."
                } else {
                    "Still couldn't find your phone. Make sure the USB cable supports data and USB debugging is turned ON."
                };
                self.phone_check_msg = Some((msg.into(), WARNING));
            }
        }
    }

    fn set_toast(&mut self, msg: impl Into<String>, color: Color32) {
        self.toast = Some((msg.into(), color, Instant::now() + Duration::from_secs(5)));
    }

    fn current_states(&self, snap: &BridgeSnapshot) -> (ControllerState, ControllerState, bool) {
        if snap.is_running {
            (snap.physical_state, snap.virtual_state, snap.physical_connected)
        } else {
            (self.preview_raw, self.preview_out, self.preview_raw.connected)
        }
    }

    fn toggle_bridge(&mut self) {
        if self.bridge.is_running() {
            self.bridge.stop();
            self.refresh_devices();
            self.refresh_hidhide();
            self.set_toast("Stopped. Your original controller is visible again.", TEXT_SECONDARY);
        } else {
            let dev = self.selected_device().cloned();
            let slot = dev.as_ref().and_then(|d| d.xinput_slot).unwrap_or(self.settings.selected_x_input_slot);
            let dz = self.settings.deadzone.clone();
            let hz = self.settings.polling_rate_hz;
            match self.bridge.start(dev.as_ref(), slot, dz, hz) {
                Ok(()) => {
                    self.refresh_devices();
                    self.refresh_hidhide();
                    self.set_toast("Stick drift fix is ON! Ready to play.", SUCCESS);
                }
                Err(e) => {
                    self.refresh_hidhide();
                    self.set_toast(e, DANGER);
                }
            }
        }
    }

    fn save_desktop_recovery_script(&mut self) {
        let userprofile = std::env::var("USERPROFILE").unwrap_or_default();
        let desktop = std::path::PathBuf::from(userprofile).join("Desktop");
        let path = desktop.join("Recover-PhysicalController.cmd");
        let script = r#"@echo off
setlocal
echo Nepi DriftBridge - Emergency Controller Recovery
echo.
net session >nul 2>&1
if %errorlevel% neq 0 (
    powershell -NoProfile -Command "Start-Process -FilePath '%~f0' -Verb RunAs"
    exit /b
)
set "HH1=C:\Program Files\Nefarius Software Solutions\HidHide\x64\HidHideCLI.exe"
set "HH2=C:\Program Files\Nefarius Software Solutions\HidHide\HidHideCLI.exe"
set "HH3=C:\Program Files (x86)\Nefarius Software Solutions\HidHide\HidHideCLI.exe"
if exist "%HH1%" ("%HH1%" --cloak-off & goto done)
if exist "%HH2%" ("%HH2%" --cloak-off & goto done)
if exist "%HH3%" ("%HH3%" --cloak-off & goto done)
echo ERROR: HidHideCLI.exe not found.
pause
exit /b 1
:done
echo Done! Your physical controller is visible again.
pause
"#;
        match std::fs::write(&path, script) {
            Ok(()) => self.set_toast(format!("Saved recovery script to {}", path.display()), SUCCESS),
            Err(e) => self.set_toast(format!("Could not save script: {e}"), DANGER),
        }
    }
}

impl eframe::App for DriftBridgeApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let snap = self.bridge.snapshot();

        if !snap.is_running && !self.demo_mode && self.last_preview_poll.elapsed() >= Duration::from_millis(33) {
            self.last_preview_poll = Instant::now();
            let slot = self
                .selected_device()
                .and_then(|d| d.xinput_slot)
                .unwrap_or(self.settings.selected_x_input_slot);
            let reader = XInputReader;
            if let Some(raw) = reader.try_get_state(slot) {
                self.preview_raw = raw;
                self.preview_out = process_state(raw, &self.settings.deadzone);
            } else {
                self.preview_raw = ControllerState::NEUTRAL;
                self.preview_out = ControllerState::NEUTRAL;
            }
        } else if self.demo_mode {
            self.preview_out = process_state(self.preview_raw, &self.settings.deadzone);
        }

        // Poll background scrcpy download completion
        let dl_state = self.scrcpy_mgr.download_state();
        match (&self.last_download_state, &dl_state) {
            (DownloadStatus::Working(_), DownloadStatus::Succeeded(msg)) => {
                self.scrcpy_install = ScrcpyManager::locate();
                self.set_toast(msg.clone(), SUCCESS);
                self.refresh_phones();
            }
            (DownloadStatus::Working(_), DownloadStatus::Failed(err)) => {
                self.set_toast(err.clone(), DANGER);
            }
            _ => {}
        }
        self.last_download_state = dl_state.clone();

        ctx.request_repaint_after(Duration::from_millis(if snap.is_running { 33 } else { 50 }));

        // Sidebar
        egui::SidePanel::left("sidebar")
            .exact_width(210.0)
            .resizable(false)
            .frame(
                egui::Frame::none()
                    .fill(BG_SIDEBAR)
                    .inner_margin(egui::Margin::symmetric(14.0, 16.0))
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE)),
            )
            .show(ctx, |ui| {
                // Brand
                ui.horizontal(|ui| {
                    let (icon_rect, _) = ui.allocate_exact_size(Vec2::splat(34.0), Sense::hover());
                    let p = ui.painter();
                    p.rect_filled(icon_rect, 8.0, Color32::from_rgb(40, 35, 25));
                    p.rect_stroke(icon_rect, 8.0, Stroke::new(1.4_f32, ACCENT));
                    p.circle_stroke(icon_rect.center(), 9.0, Stroke::new(2.0_f32, ACCENT));
                    p.circle_filled(icon_rect.center(), 4.5, Color32::from_rgba_unmultiplied(229, 169, 60, 75));
                    p.circle_filled(icon_rect.center(), 2.2, ACCENT_BRIGHT);

                    ui.add_space(6.0);
                    ui.vertical(|ui| {
                        ui.label(RichText::new("Nepi DriftBridge").size(15.0).strong().color(TEXT_PRIMARY));
                        ui.label(RichText::new("Fix Stick Drift").size(10.5).color(ACCENT));
                    });
                });

                ui.add_space(18.0);
                ui.label(RichText::new("SIMPLE").size(10.0).strong().color(TEXT_MUTED));
                ui.add_space(4.0);
                self.nav_item(ui, Page::Home, "Home");
                self.nav_item(ui, Page::Phone, "Play on Phone");
                self.nav_item(ui, Page::FineTune, "Fine-Tune Sticks");
                self.nav_item(ui, Page::Test, "Test Controller");

                ui.add_space(14.0);
                ui.label(RichText::new("SETUP & HELP").size(10.0).strong().color(TEXT_MUTED));
                ui.add_space(4.0);
                self.nav_item(ui, Page::Devices, "Controllers");
                self.nav_item(ui, Page::Drivers, "Drivers");
                self.nav_item(ui, Page::Settings, "Settings");
                self.nav_item(ui, Page::About, "About");

                ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
                    let emerg_btn = egui::Button::new(
                        RichText::new("Emergency Fix").size(12.0).strong().color(Color32::from_rgb(252, 165, 165)),
                    )
                    .fill(Color32::from_rgb(45, 20, 24))
                    .stroke(Stroke::new(1.0_f32, Color32::from_rgb(127, 29, 29)))
                    .rounding(6.0)
                    .min_size(Vec2::new(ui.available_width(), 34.0));
                    if ui
                        .add(emerg_btn)
                        .on_hover_text("If your controller ever disappears, click this to bring it right back")
                        .clicked()
                    {
                        match self.bridge.emergency_recover() {
                            Ok(()) => {
                                self.refresh_hidhide();
                                self.set_toast("Emergency fix complete! Your controller is visible.", SUCCESS);
                            }
                            Err(e) => self.set_toast(e, DANGER),
                        }
                    }

                    ui.add_space(8.0);
                    let status_color = match snap.lifecycle {
                        LifecycleState::Active => SUCCESS,
                        LifecycleState::Initializing | LifecycleState::ControllerConnected | LifecycleState::VirtualCreated => ACCENT,
                        LifecycleState::OriginalHidden => WARNING,
                        LifecycleState::ErrorRecoveryRequired => DANGER,
                        LifecycleState::Stopped => TEXT_MUTED,
                    };
                    egui::Frame::none()
                        .fill(BG_INNER)
                        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                        .rounding(6.0)
                        .inner_margin(egui::Margin::symmetric(10.0, 8.0))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                let (r, _) = ui.allocate_exact_size(Vec2::splat(9.0), Sense::hover());
                                ui.painter().circle_filled(r.center(), 4.2, status_color);
                                ui.label(RichText::new(snap.lifecycle.label()).size(11.5).strong().color(TEXT_PRIMARY));
                            });
                            let sub = if snap.is_running {
                                format!("{:.0} updates/sec", snap.measured_hz)
                            } else if self.preview_raw.connected {
                                "Controller plugged in".into()
                            } else {
                                "No controller detected".into()
                            };
                            ui.label(RichText::new(sub).size(10.5).color(TEXT_MUTED));
                        });
                });
            });

        // Main panel
        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(BG_CANVAS).inner_margin(egui::Margin::symmetric(22.0, 16.0)))
            .show(ctx, |ui| {
                if let Some((msg, color, expires)) = self.toast.clone() {
                    if Instant::now() < expires {
                        egui::Frame::none()
                            .fill(Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 28))
                            .stroke(Stroke::new(1.0_f32, color))
                            .rounding(6.0)
                            .inner_margin(egui::Margin::symmetric(12.0, 7.0))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.label(RichText::new(msg).size(12.0).color(TEXT_PRIMARY));
                            });
                        ui.add_space(10.0);
                    } else {
                        self.toast = None;
                    }
                }

                egui::ScrollArea::vertical().auto_shrink([false; 2]).show(ui, |ui| match self.page {
                    Page::Home => self.render_home(ui, &snap),
                    Page::Phone => self.render_phone(ui, &dl_state),
                    Page::FineTune => self.render_fine_tune(ui, &snap),
                    Page::Test => self.render_test(ui, &snap),
                    Page::Devices => self.render_devices(ui, &snap),
                    Page::Drivers => self.render_drivers(ui),
                    Page::Settings => self.render_settings(ui),
                    Page::About => self.render_about(ui),
                });
            });

        if self.show_phone_tutorial {
            self.render_phone_tutorial(ctx);
        }
    }
}

impl DriftBridgeApp {
    fn nav_item(&mut self, ui: &mut egui::Ui, page: Page, label: &str) {
        let active = self.page == page;
        let bg = if active { Color32::from_rgb(44, 42, 36) } else { Color32::TRANSPARENT };
        let fg = if active { TEXT_PRIMARY } else { TEXT_SECONDARY };
        let desired = Vec2::new(ui.available_width(), 34.0);
        let (rect, resp) = ui.allocate_exact_size(desired, Sense::click());
        let p = ui.painter();

        if active || resp.hovered() {
            p.rect_filled(rect, 6.0, if active { bg } else { BG_SURFACE });
        }
        if active {
            let bar = Rect::from_min_size(Pos2::new(rect.left() + 4.0, rect.center().y - 8.0), Vec2::new(3.0, 16.0));
            p.rect_filled(bar, 1.5, ACCENT);
        }
        p.text(
            Pos2::new(rect.left() + 16.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            label,
            FontId::proportional(13.0),
            fg,
        );
        if resp.clicked() {
            self.page = page;
        }
    }

    fn render_home(&mut self, ui: &mut egui::Ui, snap: &BridgeSnapshot) {
        let (raw, out, connected) = self.current_states(snap);

        // Hero header + primary START/STOP button
        card_compact(ui, |ui| {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(RichText::new("Stop Stick Drift in One Click").size(19.0).strong().color(TEXT_PRIMARY));
                    ui.add_space(2.0);
                    let subtitle = if snap.is_running {
                        "Protection is ON. Your games now see the clean, steady controller."
                    } else if connected {
                        "Controller ready. Click Start and we handle everything automatically."
                    } else {
                        "Plug in your Xbox controller, then click Start."
                    };
                    ui.label(RichText::new(subtitle).size(12.5).color(TEXT_SECONDARY));
                });

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let btn_text = if snap.is_running { "STOP" } else { "START" };
                    let btn_bg = if snap.is_running { DANGER } else { ACCENT };
                    let btn_fg = if snap.is_running { Color32::WHITE } else { TEXT_ON_ACCENT };
                    let btn = egui::Button::new(RichText::new(btn_text).size(15.0).strong().color(btn_fg))
                        .fill(btn_bg)
                        .rounding(8.0)
                        .min_size(Vec2::new(124.0, 44.0));
                    if ui.add(btn).clicked() {
                        self.toggle_bridge();
                    }

                    ui.add_space(6.0);
                    let phone_btn = egui::Button::new(
                        RichText::new("Play on Phone").size(12.5).strong().color(TEXT_PRIMARY),
                    )
                    .fill(BG_SURFACE)
                    .stroke(Stroke::new(1.0_f32, BORDER))
                    .rounding(8.0)
                    .min_size(Vec2::new(126.0, 44.0));
                    if ui.add(phone_btn).on_hover_text("Check for your connected Android phone and open scrcpy").clicked() {
                        self.open_phone_flow(false);
                    }
                });
            });
        });

        ui.add_space(10.0);

        if let Some(ref err) = snap.last_error {
            egui::Frame::none()
                .fill(Color32::from_rgb(44, 18, 22))
                .stroke(Stroke::new(1.0_f32, DANGER))
                .rounding(8.0)
                .inner_margin(egui::Margin::symmetric(14.0, 9.0))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new(err).size(12.0).color(Color32::from_rgb(252, 165, 165)));
                });
            ui.add_space(10.0);
        }

        // THE SIMPLE SLIDER
        card_compact(ui, |ui| {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(RichText::new("FIX STICK DRIFT  (LEFT STICK)").size(10.5).strong().color(ACCENT));
                    ui.label(
                        RichText::new("Slide right until the dot stays centered when you let go.")
                            .size(12.0)
                            .color(TEXT_SECONDARY),
                    );
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!("{:.0}%", self.settings.deadzone.left_stick_deadzone_percent))
                            .size(26.0)
                            .strong()
                            .color(ACCENT_BRIGHT),
                    );
                });
            });

            ui.add_space(6.0);
            let mut dz = self.settings.deadzone.left_stick_deadzone_percent;
            ui.spacing_mut().slider_width = (ui.available_width() - 8.0).max(200.0);
            let slider = egui::Slider::new(&mut dz, 0.0..=30.0)
                .step_by(0.5)
                .show_value(false)
                .trailing_fill(true);
            if ui.add(slider).changed() {
                self.settings.deadzone.left_stick_deadzone_percent = dz;
                self.save_settings();
            }

            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("Presets:").size(11.5).color(TEXT_MUTED));
                for (label, val) in [("Off", 0.0), ("Light 5%", 5.0), ("Normal 10%", 10.0), ("Strong 15%", 15.0), ("Heavy 20%", 20.0)] {
                    let selected = (self.settings.deadzone.left_stick_deadzone_percent - val).abs() < 0.25;
                    let b = egui::Button::new(
                        RichText::new(label)
                            .size(11.5)
                            .color(if selected { TEXT_ON_ACCENT } else { TEXT_PRIMARY }),
                    )
                    .fill(if selected { ACCENT } else { BG_SURFACE })
                    .rounding(5.0)
                    .stroke(Stroke::new(1.0_f32, if selected { ACCENT } else { BORDER }));
                    if ui.add(b).clicked() {
                        self.settings.deadzone.left_stick_deadzone_percent = val;
                        self.save_settings();
                    }
                }
            });
        });

        ui.add_space(10.0);

        // Live Stick Visualizers — compact so the entire Home page fits without scrolling!
        ui.columns(2, |cols| {
            card_compact(&mut cols[0], |ui| {
                let filtering = (raw.left_x != 0 || raw.left_y != 0) && out.left_x == 0 && out.left_y == 0;
                ui.horizontal(|ui| {
                    ui.label(RichText::new("LEFT STICK").size(10.5).strong().color(TEXT_MUTED));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let (badge, col) = if filtering {
                            ("Drift blocked!", SUCCESS)
                        } else if out.left_x != 0 || out.left_y != 0 {
                            ("Moving cleanly", ACCENT)
                        } else {
                            ("Centered", TEXT_MUTED)
                        };
                        pill(ui, badge, col);
                    });
                });
                ui.add_space(4.0);
                draw_stick(
                    ui, 178.0, raw.left_x, raw.left_y, out.left_x, out.left_y,
                    self.settings.deadzone.left_stick_deadzone_percent,
                    self.settings.deadzone.left_stick_deadzone_x_percent,
                    self.settings.deadzone.left_stick_deadzone_y_percent,
                    self.settings.deadzone.mode,
                );
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    legend_dot(ui, Color32::from_rgb(226, 228, 233), "Real stick");
                    ui.add_space(14.0);
                    legend_dot(ui, SUCCESS, "Calibrated output");
                });
            });

            card_compact(&mut cols[1], |ui| {
                let filtering = (raw.right_x != 0 || raw.right_y != 0) && out.right_x == 0 && out.right_y == 0;
                ui.horizontal(|ui| {
                    ui.label(RichText::new("RIGHT STICK").size(10.5).strong().color(TEXT_MUTED));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let (badge, col) = if filtering {
                            ("Drift blocked!", SUCCESS)
                        } else if out.right_x != 0 || out.right_y != 0 {
                            ("Moving cleanly", ACCENT)
                        } else {
                            ("Centered", TEXT_MUTED)
                        };
                        pill(ui, badge, col);
                    });
                });
                ui.add_space(4.0);
                draw_stick(
                    ui, 178.0, raw.right_x, raw.right_y, out.right_x, out.right_y,
                    self.settings.deadzone.right_stick_deadzone_percent,
                    self.settings.deadzone.right_stick_deadzone_x_percent,
                    self.settings.deadzone.right_stick_deadzone_y_percent,
                    self.settings.deadzone.mode,
                );
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    legend_dot(ui, Color32::from_rgb(226, 228, 233), "Real stick");
                    ui.add_space(14.0);
                    legend_dot(ui, SUCCESS, "Calibrated output");
                });
            });
        });

        ui.add_space(10.0);

        // 5-step status bar
        card_compact(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("STATUS").size(10.5).strong().color(TEXT_MUTED));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(RichText::new(&snap.message).size(11.5).color(TEXT_SECONDARY));
                });
            });
            ui.add_space(8.0);
            ui.columns(5, |cols| {
                stage_chip(&mut cols[0], "1. Controller", snap.stage_physical);
                stage_chip(&mut cols[1], "2. Capture", snap.stage_capture);
                stage_chip(&mut cols[2], "3. Fix Drift", snap.stage_deadzone);
                stage_chip(&mut cols[3], "4. Virtual Pad", snap.stage_virtual);
                stage_chip(&mut cols[4], "5. Hide Original", snap.stage_hidhide);
            });
        });
    }

    fn render_phone(&mut self, ui: &mut egui::Ui, dl_state: &DownloadStatus) {
        let scrcpy_running = self.scrcpy_mgr.is_scrcpy_running();
        let installed = self.scrcpy_install.is_some();

        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(RichText::new("Play on Phone").size(20.0).strong());
                ui.label(
                    RichText::new("Mirror your Android phone screen with UHID gamepad and SDK keyboard & mouse.")
                        .size(12.0)
                        .color(TEXT_SECONDARY),
                );
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button("Setup Tutorial").clicked() {
                    self.show_phone_tutorial = true;
                }
                if ui.button("Check for Phone").clicked() {
                    self.refresh_phones();
                }
            });
        });

        ui.add_space(12.0);

        // Download / Open Phone Hero Card
        card_compact(ui, |ui| {
            if !installed {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(RichText::new("SCRCPY NOT INSTALLED").size(10.5).strong().color(WARNING));
                        ui.add_space(2.0);
                        ui.label(
                            RichText::new("Download the official scrcpy release from GitHub directly into Nepi DriftBridge.")
                                .size(12.5)
                                .color(TEXT_SECONDARY),
                        );
                        if let DownloadStatus::Working(msg) = dl_state {
                            ui.add_space(4.0);
                            ui.label(RichText::new(msg).size(12.0).color(ACCENT_BRIGHT));
                        } else if let DownloadStatus::Failed(err) = dl_state {
                            ui.add_space(4.0);
                            ui.label(RichText::new(err).size(12.0).color(DANGER));
                        }
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let busy = matches!(dl_state, DownloadStatus::Working(_));
                        let label = if busy { "Downloading..." } else { "Download scrcpy" };
                        let btn = egui::Button::new(RichText::new(label).size(13.5).strong().color(TEXT_ON_ACCENT))
                            .fill(ACCENT)
                            .rounding(8.0)
                            .min_size(Vec2::new(158.0, 42.0));
                        if ui.add_enabled(!busy, btn).clicked() {
                            self.scrcpy_mgr.start_download();
                        }
                    });
                });
            } else {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("SCRCPY READY").size(10.5).strong().color(SUCCESS));
                            if let Some(ref inst) = self.scrcpy_install {
                                pill(ui, if inst.is_managed { "Managed" } else { "System PATH" }, ACCENT);
                            }
                        });
                        ui.add_space(3.0);
                        let sub = if scrcpy_running {
                            "Your phone window is open! Press START on Home if your controller isn't bridged yet."
                        } else if self.phones.iter().any(|p| p.state == PhoneState::Ready) {
                            "Phone detected and ready. Click Play on Phone to mirror it right now."
                        } else {
                            "Click Open Phone to check USB connection, or open the Setup Tutorial."
                        };
                        ui.label(RichText::new(sub).size(12.5).color(TEXT_SECONDARY));
                    });

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if scrcpy_running {
                            let btn = egui::Button::new(RichText::new("Close Phone").size(13.5).strong().color(Color32::WHITE))
                                .fill(DANGER)
                                .rounding(8.0)
                                .min_size(Vec2::new(150.0, 44.0));
                            if ui.add(btn).clicked() {
                                self.scrcpy_mgr.close();
                                self.set_toast("Phone window closed.", TEXT_SECONDARY);
                            }
                        } else {
                            let btn = egui::Button::new(RichText::new("Play on Phone").size(13.5).strong().color(TEXT_ON_ACCENT))
                                .fill(ACCENT)
                                .rounding(8.0)
                                .min_size(Vec2::new(150.0, 44.0));
                            if ui.add(btn).clicked() {
                                self.open_phone_flow(false);
                            }
                        }
                    });
                });

                if let Some((ref msg, col)) = self.phone_check_msg {
                    ui.add_space(8.0);
                    egui::Frame::none()
                        .fill(Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), 24))
                        .stroke(Stroke::new(1.0_f32, col))
                        .rounding(6.0)
                        .inner_margin(egui::Margin::symmetric(10.0, 6.0))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(RichText::new(msg).size(12.0).color(TEXT_PRIMARY));
                        });
                }
            }
        });

        ui.add_space(12.0);

        // Connected Phones Card
        card_compact(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("CONNECTED PHONES").size(10.5).strong().color(TEXT_MUTED));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.small_button("Need help connecting?").clicked() {
                        self.show_phone_tutorial = true;
                    }
                });
            });
            ui.add_space(8.0);

            if self.phones.is_empty() {
                ui.label(RichText::new("No Android phone detected yet.").size(12.5).color(TEXT_SECONDARY));
                ui.add_space(4.0);
                ui.label(
                    RichText::new("Plug in your phone with a USB cable, enable Developer Options & USB Debugging, then click Open Phone.")
                        .size(11.5)
                        .color(TEXT_MUTED),
                );
            } else {
                for (i, phone) in self.phones.iter().enumerate() {
                    let selected = i == self.selected_phone_idx;
                    let badge_col = match phone.state {
                        PhoneState::Ready => SUCCESS,
                        PhoneState::Unauthorized => WARNING,
                        PhoneState::Offline => DANGER,
                    };
                    egui::Frame::none()
                        .fill(if selected { Color32::from_rgb(40, 38, 33) } else { BG_INNER })
                        .stroke(Stroke::new(1.0_f32, if selected { ACCENT } else { BORDER }))
                        .rounding(6.0)
                        .inner_margin(egui::Margin::symmetric(12.0, 8.0))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                let resp = ui.add(
                                    egui::Label::new(
                                        RichText::new(phone.display_name())
                                            .strong()
                                            .size(12.5)
                                            .color(if selected { TEXT_PRIMARY } else { TEXT_SECONDARY }),
                                    )
                                    .sense(Sense::click()),
                                );
                                if resp.clicked() {
                                    self.selected_phone_idx = i;
                                }
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    pill(ui, phone.state.friendly_label(), badge_col);
                                    if phone.serial.contains(':') {
                                        pill(ui, "Wi-Fi", ACCENT);
                                    }
                                });
                            });
                        });
                    ui.add_space(4.0);
                }
            }
        });

        ui.add_space(12.0);

        // Wi-Fi Mode (Wireless scrcpy) Card
        card_compact(ui, |ui| {
            let mut changed = false;
            ui.horizontal(|ui| {
                ui.label(RichText::new("WI-FI MODE (WIRELESS)").size(10.5).strong().color(ACCENT));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    changed |= ui.checkbox(&mut self.settings.scrcpy.wifi_enabled, "Use Wi-Fi mode (--tcpip)").changed();
                });
            });
            ui.add_space(3.0);
            ui.label(
                RichText::new("Plug in USB once with IP empty to switch to Wi-Fi automatically, or enter your phone's IP:Port to connect without a cable.")
                    .size(11.5)
                    .color(TEXT_SECONDARY),
            );
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.allocate_ui_with_layout(Vec2::new(72.0, 22.0), Layout::left_to_right(Align::Center), |ui| {
                    ui.label(RichText::new("IP:Port").size(12.0).strong());
                });
                changed |= ui
                    .add(
                        egui::TextEdit::singleline(&mut self.settings.scrcpy.wifi_address)
                            .hint_text("e.g. 192.168.1.42:5555 (leave empty for USB auto-switch)")
                            .desired_width(270.0),
                    )
                    .changed();
                if ui.button("Connect Wi-Fi").clicked() {
                    if let Some(inst) = self.scrcpy_install.clone() {
                        match self.scrcpy_mgr.connect_wifi(&inst, &self.settings.scrcpy.wifi_address) {
                            Ok(msg) => {
                                self.set_toast(msg, SUCCESS);
                                self.refresh_phones();
                            }
                            Err(e) => self.set_toast(e, DANGER),
                        }
                    } else {
                        self.set_toast("Download scrcpy first.", WARNING);
                    }
                }
                if ui.button("Disconnect").clicked() {
                    if let Some(inst) = self.scrcpy_install.clone() {
                        let _ = self.scrcpy_mgr.disconnect_wifi(&inst);
                        self.refresh_phones();
                        self.set_toast("Disconnected Wi-Fi ADB devices.", TEXT_SECONDARY);
                    }
                }
            });
            ui.add_space(4.0);
            ui.collapsing("Android 11+ Wireless Debugging Pairing", |ui| {
                ui.label(
                    RichText::new("On your phone: Developer options > Wireless debugging > Pair device with pairing code.")
                        .size(11.0)
                        .color(TEXT_MUTED),
                );
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.wifi_pair_addr)
                            .hint_text("Pair IP:Port")
                            .desired_width(150.0),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut self.wifi_pair_code)
                            .hint_text("6-digit code")
                            .desired_width(100.0),
                    );
                    if ui.button("Pair Phone").clicked() {
                        if let Some(inst) = self.scrcpy_install.clone() {
                            match self.scrcpy_mgr.pair_wifi(&inst, &self.wifi_pair_addr, &self.wifi_pair_code) {
                                Ok(msg) => self.set_toast(format!("Paired! {msg}"), SUCCESS),
                                Err(e) => self.set_toast(e, DANGER),
                            }
                        } else {
                            self.set_toast("Download scrcpy first.", WARNING);
                        }
                    }
                });
            });

            if changed {
                self.save_settings();
            }
        });

        ui.add_space(10.0);

        // Quick Presets Card (Default: Gacha / Action)
        card_compact(ui, |ui| {
            let active_preset = self.settings.scrcpy.matching_preset();
            let mut hovered_preset: Option<ScrcpyPreset> = None;

            ui.horizontal(|ui| {
                ui.label(RichText::new("QUICK PRESETS").size(10.5).strong().color(ACCENT));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.small_button("Reset to Default").clicked() {
                        self.settings.scrcpy = ScrcpySettings::default();
                        self.save_settings();
                        self.set_toast("Reset phone options to Gacha / Action default.", SUCCESS);
                    }
                });
            });
            ui.add_space(6.0);

            ui.horizontal_wrapped(|ui| {
                for &preset in ScrcpyPreset::ALL {
                    let selected = active_preset == Some(preset);
                    let btn = egui::Button::new(
                        RichText::new(preset.label())
                            .size(11.5)
                            .strong()
                            .color(if selected { TEXT_ON_ACCENT } else { TEXT_PRIMARY }),
                    )
                    .fill(if selected { ACCENT } else { BG_SURFACE })
                    .stroke(Stroke::new(1.0_f32, if selected { ACCENT } else { BORDER }))
                    .rounding(5.0);
                    let resp = ui.add(btn);
                    if resp.hovered() {
                        hovered_preset = Some(preset);
                    }
                    if resp.clicked() {
                        self.settings.scrcpy = ScrcpySettings::from_preset(preset);
                        self.save_settings();
                        self.set_toast(format!("Applied preset: {}", preset.label()), ACCENT);
                    }
                }
            });

            let tip = hovered_preset
                .or(active_preset)
                .map(ScrcpyPreset::summary)
                .unwrap_or("Custom settings active. Click a preset above or Reset to Default.");
            ui.add_space(4.0);
            ui.label(RichText::new(tip).size(11.5).color(TEXT_SECONDARY));
        });

        ui.add_space(10.0);

        // Controls Sent to Phone Card
        card_compact(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("CONTROLS SENT TO PHONE").size(10.5).strong().color(ACCENT));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.small_button("Reset Phone Options").clicked() {
                        self.settings.scrcpy = ScrcpySettings::default();
                        self.save_settings();
                    }
                });
            });
            ui.add_space(6.0);

            let mut changed = false;

            ui.horizontal(|ui| {
                ui.allocate_ui_with_layout(Vec2::new(92.0, 22.0), Layout::left_to_right(Align::Center), |ui| {
                    ui.label(RichText::new("Gamepad").size(12.0).strong());
                });
                changed |= mode_chip(ui, &mut self.settings.scrcpy.gamepad_mode, GamepadMode::Uhid, "UHID (Best)");
                changed |= mode_chip(ui, &mut self.settings.scrcpy.gamepad_mode, GamepadMode::Aoa, "AOA");
                changed |= mode_chip(ui, &mut self.settings.scrcpy.gamepad_mode, GamepadMode::Disabled, "Off");
            });
            ui.add_space(3.0);

            ui.horizontal(|ui| {
                ui.allocate_ui_with_layout(Vec2::new(92.0, 22.0), Layout::left_to_right(Align::Center), |ui| {
                    ui.label(RichText::new("Keyboard").size(12.0).strong());
                });
                changed |= mode_chip(ui, &mut self.settings.scrcpy.keyboard_mode, InputMode::Sdk, "SDK (Best)");
                changed |= mode_chip(ui, &mut self.settings.scrcpy.keyboard_mode, InputMode::Uhid, "UHID");
                changed |= mode_chip(ui, &mut self.settings.scrcpy.keyboard_mode, InputMode::Aoa, "AOA");
                changed |= mode_chip(ui, &mut self.settings.scrcpy.keyboard_mode, InputMode::Disabled, "Off");
            });
            ui.add_space(3.0);

            ui.horizontal(|ui| {
                ui.allocate_ui_with_layout(Vec2::new(92.0, 22.0), Layout::left_to_right(Align::Center), |ui| {
                    ui.label(RichText::new("Mouse").size(12.0).strong());
                });
                changed |= mode_chip(ui, &mut self.settings.scrcpy.mouse_mode, InputMode::Sdk, "SDK (Best)");
                changed |= mode_chip(ui, &mut self.settings.scrcpy.mouse_mode, InputMode::Uhid, "UHID");
                changed |= mode_chip(ui, &mut self.settings.scrcpy.mouse_mode, InputMode::Aoa, "AOA");
                changed |= mode_chip(ui, &mut self.settings.scrcpy.mouse_mode, InputMode::Disabled, "Off");
            });

            if changed {
                self.save_settings();
            }
        });

        ui.add_space(10.0);

        // Video Quality & Encoders Card
        card_compact(ui, |ui| {
            let mut changed = false;
            ui.horizontal(|ui| {
                ui.label(RichText::new("VIDEO QUALITY & ENCODER").size(10.5).strong().color(ACCENT));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    changed |= ui.checkbox(&mut self.settings.scrcpy.video_enabled, "Enable Video").changed();
                });
            });

            if self.settings.scrcpy.video_enabled {
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.allocate_ui_with_layout(Vec2::new(92.0, 22.0), Layout::left_to_right(Align::Center), |ui| {
                        ui.label(RichText::new("Bitrate").size(12.0).strong());
                    });
                    for mbps in [4u32, 8, 12, 20, 30, 50] {
                        changed |= mode_chip(ui, &mut self.settings.scrcpy.video_bitrate_mbps, mbps, &format!("{mbps}M"));
                    }
                });
                ui.spacing_mut().slider_width = (ui.available_width() - 110.0).max(160.0);
                changed |= ui
                    .add(
                        egui::Slider::new(&mut self.settings.scrcpy.video_bitrate_mbps, 1..=100)
                            .suffix(" Mbps")
                            .trailing_fill(true),
                    )
                    .changed();

                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    ui.allocate_ui_with_layout(Vec2::new(92.0, 22.0), Layout::left_to_right(Align::Center), |ui| {
                        ui.label(RichText::new("Codec").size(12.0).strong());
                    });
                    changed |= mode_chip(ui, &mut self.settings.scrcpy.video_codec, VideoCodec::H264, "H.264");
                    changed |= mode_chip(ui, &mut self.settings.scrcpy.video_codec, VideoCodec::H265, "H.265");
                    changed |= mode_chip(ui, &mut self.settings.scrcpy.video_codec, VideoCodec::Av1, "AV1");
                    changed |= mode_chip(ui, &mut self.settings.scrcpy.video_codec, VideoCodec::Vp8, "VP8");
                    changed |= mode_chip(ui, &mut self.settings.scrcpy.video_codec, VideoCodec::Vp9, "VP9");
                });

                ui.add_space(3.0);
                ui.horizontal_wrapped(|ui| {
                    ui.allocate_ui_with_layout(Vec2::new(92.0, 22.0), Layout::left_to_right(Align::Center), |ui| {
                        ui.label(RichText::new("Resolution").size(12.0).strong());
                    });
                    for (val, lbl) in [(0u32, "Native"), (1280, "720p/1280"), (1920, "1080p/1920"), (2560, "1440p/2560")] {
                        changed |= mode_chip(ui, &mut self.settings.scrcpy.max_size, val, lbl);
                    }
                });

                ui.add_space(3.0);
                ui.horizontal_wrapped(|ui| {
                    ui.allocate_ui_with_layout(Vec2::new(92.0, 22.0), Layout::left_to_right(Align::Center), |ui| {
                        ui.label(RichText::new("Max FPS").size(12.0).strong());
                    });
                    for (val, lbl) in [(0u32, "Auto"), (30, "30"), (60, "60"), (90, "90"), (120, "120")] {
                        changed |= mode_chip(ui, &mut self.settings.scrcpy.max_fps, val, lbl);
                    }
                });

                ui.add_space(3.0);
                ui.horizontal_wrapped(|ui| {
                    ui.allocate_ui_with_layout(Vec2::new(92.0, 22.0), Layout::left_to_right(Align::Center), |ui| {
                        ui.label(RichText::new("Renderer").size(12.0).strong());
                    });
                    changed |= mode_chip(ui, &mut self.settings.scrcpy.render_driver, RenderDriver::Auto, "Auto");
                    changed |= mode_chip(ui, &mut self.settings.scrcpy.render_driver, RenderDriver::Direct3D, "Direct3D");
                    changed |= mode_chip(ui, &mut self.settings.scrcpy.render_driver, RenderDriver::OpenGL, "OpenGL");
                    changed |= mode_chip(ui, &mut self.settings.scrcpy.render_driver, RenderDriver::OpenGLES2, "GLES2");
                    changed |= mode_chip(ui, &mut self.settings.scrcpy.render_driver, RenderDriver::Software, "Software");
                });

                ui.add_space(5.0);
                ui.horizontal(|ui| {
                    ui.allocate_ui_with_layout(Vec2::new(92.0, 22.0), Layout::left_to_right(Align::Center), |ui| {
                        ui.label(RichText::new("Encoder").size(12.0).strong());
                    });
                    if self.video_encoders.is_empty() {
                        changed |= ui
                            .add(
                                egui::TextEdit::singleline(&mut self.settings.scrcpy.video_encoder)
                                    .hint_text("Auto (or click Detect Encoders)")
                                    .desired_width(240.0),
                            )
                            .changed();
                    } else {
                        let cur = if self.settings.scrcpy.video_encoder.is_empty() {
                            "Auto".to_string()
                        } else {
                            self.settings.scrcpy.video_encoder.clone()
                        };
                        egui::ComboBox::from_id_salt("video_enc_combo")
                            .selected_text(cur)
                            .width(240.0)
                            .show_ui(ui, |ui| {
                                if ui.selectable_label(self.settings.scrcpy.video_encoder.is_empty(), "Auto").clicked() {
                                    self.settings.scrcpy.video_encoder.clear();
                                    changed = true;
                                }
                                for enc in &self.video_encoders {
                                    if ui.selectable_label(self.settings.scrcpy.video_encoder == *enc, enc).clicked() {
                                        self.settings.scrcpy.video_encoder = enc.clone();
                                        changed = true;
                                    }
                                }
                            });
                    }
                    if ui.button("Detect Encoders").clicked() {
                        if let Some(inst) = self.scrcpy_install.clone() {
                            let serial = self.phones.get(self.selected_phone_idx).map(|p| p.serial.clone());
                            match self.scrcpy_mgr.list_encoders(&inst, serial.as_deref()) {
                                Ok((v, a)) => {
                                    let vc = v.len();
                                    let ac = a.len();
                                    self.video_encoders = v;
                                    self.audio_encoders = a;
                                    self.set_toast(format!("Found {vc} video and {ac} audio encoder(s) on phone."), SUCCESS);
                                }
                                Err(e) => self.set_toast(format!("Could not list encoders: {e}"), WARNING),
                            }
                        }
                    }
                });

                ui.add_space(3.0);
                ui.horizontal(|ui| {
                    ui.allocate_ui_with_layout(Vec2::new(92.0, 22.0), Layout::left_to_right(Align::Center), |ui| {
                        ui.label(RichText::new("Buffer (ms)").size(12.0).strong());
                    });
                    changed |= ui
                        .add(egui::Slider::new(&mut self.settings.scrcpy.video_buffer_ms, 0..=200).suffix(" ms").trailing_fill(true))
                        .changed();
                });
            }

            if changed {
                self.save_settings();
            }
        });

        ui.add_space(10.0);

        // Audio & Voice Quality Card
        card_compact(ui, |ui| {
            let mut changed = false;
            ui.horizontal(|ui| {
                ui.label(RichText::new("AUDIO & VOICE QUALITY").size(10.5).strong().color(ACCENT));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    changed |= ui.checkbox(&mut self.settings.scrcpy.audio_enabled, "Enable Audio").changed();
                });
            });

            if self.settings.scrcpy.audio_enabled {
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.allocate_ui_with_layout(Vec2::new(92.0, 22.0), Layout::left_to_right(Align::Center), |ui| {
                        ui.label(RichText::new("Quality").size(12.0).strong());
                    });
                    for kbps in [64u32, 128, 192, 256, 320] {
                        changed |= mode_chip(ui, &mut self.settings.scrcpy.audio_bitrate_kbps, kbps, &format!("{kbps}K"));
                    }
                });

                ui.add_space(3.0);
                ui.horizontal_wrapped(|ui| {
                    ui.allocate_ui_with_layout(Vec2::new(92.0, 22.0), Layout::left_to_right(Align::Center), |ui| {
                        ui.label(RichText::new("Codec").size(12.0).strong());
                    });
                    changed |= mode_chip(ui, &mut self.settings.scrcpy.audio_codec, AudioCodec::Opus, "Opus (Best)");
                    changed |= mode_chip(ui, &mut self.settings.scrcpy.audio_codec, AudioCodec::Aac, "AAC");
                    changed |= mode_chip(ui, &mut self.settings.scrcpy.audio_codec, AudioCodec::Flac, "FLAC");
                    changed |= mode_chip(ui, &mut self.settings.scrcpy.audio_codec, AudioCodec::Raw, "RAW");
                });

                ui.add_space(3.0);
                ui.horizontal_wrapped(|ui| {
                    ui.allocate_ui_with_layout(Vec2::new(92.0, 22.0), Layout::left_to_right(Align::Center), |ui| {
                        ui.label(RichText::new("Source").size(12.0).strong());
                    });
                    changed |= mode_chip(ui, &mut self.settings.scrcpy.audio_source, AudioSource::Output, "Game Audio");
                    changed |= mode_chip(ui, &mut self.settings.scrcpy.audio_source, AudioSource::Playback, "Playback");
                    changed |= mode_chip(ui, &mut self.settings.scrcpy.audio_source, AudioSource::Mic, "Mic");
                    changed |= mode_chip(ui, &mut self.settings.scrcpy.audio_source, AudioSource::MicVoiceComm, "Voice Mic");
                    changed |= mode_chip(ui, &mut self.settings.scrcpy.audio_source, AudioSource::MicUnprocessed, "Raw Mic");
                });

                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.allocate_ui_with_layout(Vec2::new(92.0, 22.0), Layout::left_to_right(Align::Center), |ui| {
                        ui.label(RichText::new("Buffer (ms)").size(12.0).strong());
                    });
                    changed |= ui
                        .add(egui::Slider::new(&mut self.settings.scrcpy.audio_buffer_ms, 0..=200).suffix(" ms").trailing_fill(true))
                        .changed();
                    ui.add_space(12.0);
                    changed |= ui.checkbox(&mut self.settings.scrcpy.audio_dup, "Keep audio on phone too").changed();
                });

                if !self.audio_encoders.is_empty() {
                    ui.add_space(3.0);
                    ui.horizontal(|ui| {
                        ui.allocate_ui_with_layout(Vec2::new(92.0, 22.0), Layout::left_to_right(Align::Center), |ui| {
                            ui.label(RichText::new("Encoder").size(12.0).strong());
                        });
                        let cur = if self.settings.scrcpy.audio_encoder.is_empty() {
                            "Auto".to_string()
                        } else {
                            self.settings.scrcpy.audio_encoder.clone()
                        };
                        egui::ComboBox::from_id_salt("audio_enc_combo")
                            .selected_text(cur)
                            .width(240.0)
                            .show_ui(ui, |ui| {
                                if ui.selectable_label(self.settings.scrcpy.audio_encoder.is_empty(), "Auto").clicked() {
                                    self.settings.scrcpy.audio_encoder.clear();
                                    changed = true;
                                }
                                for enc in &self.audio_encoders {
                                    if ui.selectable_label(self.settings.scrcpy.audio_encoder == *enc, enc).clicked() {
                                        self.settings.scrcpy.audio_encoder = enc.clone();
                                        changed = true;
                                    }
                                }
                            });
                    });
                }
            }

            if changed {
                self.save_settings();
            }
        });

        ui.add_space(10.0);

        // Display, Window & Extra Options Card
        card_compact(ui, |ui| {
            let mut changed = false;
            ui.label(RichText::new("DISPLAY, WINDOW & EXTRA OPTIONS").size(10.5).strong().color(ACCENT));
            ui.add_space(6.0);

            ui.columns(2, |cols| {
                changed |= cols[0].checkbox(&mut self.settings.scrcpy.keep_awake, "Keep phone awake").changed();
                changed |= cols[0].checkbox(&mut self.settings.scrcpy.turn_screen_off, "Turn phone screen off while playing").changed();
                changed |= cols[0].checkbox(&mut self.settings.scrcpy.power_off_on_close, "Turn screen off when closing").changed();
                changed |= cols[0].checkbox(&mut self.settings.scrcpy.show_touches, "Show touch dots on screen").changed();

                changed |= cols[1].checkbox(&mut self.settings.scrcpy.fullscreen, "Start in fullscreen").changed();
                changed |= cols[1].checkbox(&mut self.settings.scrcpy.always_on_top, "Always on top").changed();
                changed |= cols[1].checkbox(&mut self.settings.scrcpy.borderless, "Borderless window").changed();
                changed |= cols[1].checkbox(&mut self.settings.scrcpy.no_clipboard_autosync, "Disable clipboard sync").changed();
                changed |= cols[1].checkbox(&mut self.settings.scrcpy.kill_adb_on_close, "Stop adb on close").changed();
            });

            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.allocate_ui_with_layout(Vec2::new(92.0, 22.0), Layout::left_to_right(Align::Center), |ui| {
                    ui.label(RichText::new("Rotation").size(12.0).strong());
                });
                changed |= mode_chip(ui, &mut self.settings.scrcpy.orientation, DisplayOrientation::Auto, "Auto");
                changed |= mode_chip(ui, &mut self.settings.scrcpy.orientation, DisplayOrientation::Deg0, "0");
                changed |= mode_chip(ui, &mut self.settings.scrcpy.orientation, DisplayOrientation::Deg90, "90");
                changed |= mode_chip(ui, &mut self.settings.scrcpy.orientation, DisplayOrientation::Deg180, "180");
                changed |= mode_chip(ui, &mut self.settings.scrcpy.orientation, DisplayOrientation::Deg270, "270");
            });

            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.allocate_ui_with_layout(Vec2::new(92.0, 22.0), Layout::left_to_right(Align::Center), |ui| {
                    ui.label(RichText::new("Extra flags").size(12.0).strong());
                });
                changed |= ui
                    .add(
                        egui::TextEdit::singleline(&mut self.settings.scrcpy.extra_args)
                            .hint_text("e.g. --print-fps --crop=1080:1920:0:0")
                            .desired_width(ui.available_width() - 10.0),
                    )
                    .changed();
            });

            ui.add_space(8.0);
            let preview_args = crate::scrcpy::build_scrcpy_args(
                self.phones.get(self.selected_phone_idx).map(|p| p.serial.as_str()),
                &self.settings.scrcpy,
            );
            egui::Frame::none().fill(BG_INNER).rounding(5.0).inner_margin(egui::Margin::symmetric(10.0, 6.0)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(
                    RichText::new(format!("scrcpy {}", preview_args.join(" ")))
                        .monospace()
                        .size(10.5)
                        .color(TEXT_MUTED),
                );
            });

            if changed {
                self.save_settings();
            }
        });
    }

    fn render_phone_tutorial(&mut self, ctx: &egui::Context) {
        let mut close_clicked = false;
        let mut confirm_clicked = false;

        // Soft backdrop (Middle order so the Foreground modal renders crisply on top)
        let screen = ctx.screen_rect();
        egui::Area::new(egui::Id::new("tutorial_backdrop"))
            .fixed_pos(screen.min)
            .order(egui::Order::Middle)
            .show(ctx, |ui| {
                let (rect, _) = ui.allocate_exact_size(screen.size(), Sense::click());
                ui.painter().rect_filled(rect, 0.0, Color32::from_rgba_unmultiplied(10, 10, 12, 195));
            });

        egui::Window::new("Connect Your Android Phone")
            .order(egui::Order::Foreground)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .fixed_size(Vec2::new(530.0, 0.0))
            .frame(
                egui::Frame::none()
                    .fill(BG_CARD)
                    .stroke(Stroke::new(1.5_f32, ACCENT))
                    .rounding(10.0)
                    .inner_margin(egui::Margin::same(22.0)),
            )
            .title_bar(false)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Connect Your Android Phone").size(18.5).strong().color(TEXT_PRIMARY));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        pill(ui, "3 Easy Steps", ACCENT);
                    });
                });
                ui.add_space(4.0);
                ui.label(
                    RichText::new("Do this once on your phone so Nepi DriftBridge can open it with scrcpy.")
                        .size(12.0)
                        .color(TEXT_SECONDARY),
                );

                ui.add_space(14.0);

                tutorial_step(
                    ui,
                    "1",
                    "Plug in your phone with a USB cable",
                    "Use a data cable (not a charge-only cable) and unlock your phone screen.",
                );
                ui.add_space(8.0);
                tutorial_step(
                    ui,
                    "2",
                    "Enable Developer Options",
                    "Open Settings > About phone > tap \"Build number\" 7 times until it says you are a developer.",
                );
                ui.add_space(8.0);
                tutorial_step(
                    ui,
                    "3",
                    "Turn on USB Debugging",
                    "Open Settings > Developer options > switch \"USB debugging\" ON. When the popup appears on your phone, tap \"Allow\".",
                );

                if let Some((ref msg, col)) = self.phone_check_msg {
                    ui.add_space(12.0);
                    egui::Frame::none()
                        .fill(Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), 26))
                        .stroke(Stroke::new(1.0_f32, col))
                        .rounding(6.0)
                        .inner_margin(egui::Margin::symmetric(12.0, 8.0))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(RichText::new(msg).size(12.0).color(TEXT_PRIMARY));
                        });
                }

                ui.add_space(16.0);
                ui.horizontal(|ui| {
                    let cancel_btn = egui::Button::new(RichText::new("Close").size(12.5).color(TEXT_SECONDARY))
                        .fill(BG_SURFACE)
                        .stroke(Stroke::new(1.0_f32, BORDER))
                        .rounding(7.0)
                        .min_size(Vec2::new(96.0, 38.0));
                    if ui.add(cancel_btn).clicked() {
                        close_clicked = true;
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let ok_btn = egui::Button::new(
                            RichText::new("I have enabled it — Open Phone")
                                .size(13.0)
                                .strong()
                                .color(TEXT_ON_ACCENT),
                        )
                        .fill(ACCENT)
                        .rounding(7.0)
                        .min_size(Vec2::new(250.0, 38.0));
                        if ui.add(ok_btn).clicked() {
                            confirm_clicked = true;
                        }
                    });
                });
            });

        if close_clicked {
            self.show_phone_tutorial = false;
        }
        if confirm_clicked {
            self.open_phone_flow(true);
        }
    }

    fn render_fine_tune(&mut self, ui: &mut egui::Ui, snap: &BridgeSnapshot) {
        let (raw, out, _) = self.current_states(snap);
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(RichText::new("Fine-Tune Sticks").size(20.0).strong());
                ui.label(RichText::new("Adjust both sticks, triggers, and advanced response options.").size(12.0).color(TEXT_SECONDARY));
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button("Reset to Defaults").clicked() {
                    self.settings.deadzone = DeadzoneSettings::default();
                    self.save_settings();
                }
            });
        });
        ui.add_space(12.0);

        ui.columns(2, |cols| {
            card_compact(&mut cols[0], |ui| {
                ui.label(RichText::new("LEFT STICK").size(10.5).strong().color(ACCENT));
                draw_stick(
                    ui, 160.0, raw.left_x, raw.left_y, out.left_x, out.left_y,
                    self.settings.deadzone.left_stick_deadzone_percent,
                    self.settings.deadzone.left_stick_deadzone_x_percent,
                    self.settings.deadzone.left_stick_deadzone_y_percent,
                    self.settings.deadzone.mode,
                );
                ui.add_space(4.0);
                ui.label(RichText::new(format!("Real: {:>5.1}%  (X {:>6}, Y {:>6})", stick_magnitude_percent(raw.left_x, raw.left_y), raw.left_x, raw.left_y)).monospace().size(11.0).color(WARNING));
                ui.label(RichText::new(format!("Out : {:>5.1}%  (X {:>6}, Y {:>6})", stick_magnitude_percent(out.left_x, out.left_y), out.left_x, out.left_y)).monospace().size(11.0).color(ACCENT_BRIGHT));
            });
            card_compact(&mut cols[1], |ui| {
                ui.label(RichText::new("RIGHT STICK").size(10.5).strong().color(ACCENT));
                draw_stick(
                    ui, 160.0, raw.right_x, raw.right_y, out.right_x, out.right_y,
                    self.settings.deadzone.right_stick_deadzone_percent,
                    self.settings.deadzone.right_stick_deadzone_x_percent,
                    self.settings.deadzone.right_stick_deadzone_y_percent,
                    self.settings.deadzone.mode,
                );
                ui.add_space(4.0);
                ui.label(RichText::new(format!("Real: {:>5.1}%  (X {:>6}, Y {:>6})", stick_magnitude_percent(raw.right_x, raw.right_y), raw.right_x, raw.right_y)).monospace().size(11.0).color(WARNING));
                ui.label(RichText::new(format!("Out : {:>5.1}%  (X {:>6}, Y {:>6})", stick_magnitude_percent(out.right_x, out.right_y), out.right_x, out.right_y)).monospace().size(11.0).color(ACCENT_BRIGHT));
            });
        });

        ui.add_space(12.0);

        card_compact(ui, |ui| {
            let mut changed = false;
            ui.horizontal(|ui| {
                ui.label(RichText::new("Shape:").size(12.5).strong());
                changed |= ui.radio_value(&mut self.settings.deadzone.mode, DeadzoneMode::Radial, "Circle (Best for most games)").changed();
                changed |= ui.radio_value(&mut self.settings.deadzone.mode, DeadzoneMode::Independent, "Separate X / Y axes").changed();
            });
            ui.add_space(8.0);

            if self.settings.deadzone.mode == DeadzoneMode::Radial {
                changed |= labeled_slider(ui, "Left Stick Drift Filter", &mut self.settings.deadzone.left_stick_deadzone_percent, 0.0..=30.0, "%");
                changed |= labeled_slider(ui, "Right Stick Drift Filter", &mut self.settings.deadzone.right_stick_deadzone_percent, 0.0..=30.0, "%");
            } else {
                changed |= labeled_slider(ui, "Left Stick Horizontal (X)", &mut self.settings.deadzone.left_stick_deadzone_x_percent, 0.0..=30.0, "%");
                changed |= labeled_slider(ui, "Left Stick Vertical (Y)", &mut self.settings.deadzone.left_stick_deadzone_y_percent, 0.0..=30.0, "%");
                changed |= labeled_slider(ui, "Right Stick Horizontal (X)", &mut self.settings.deadzone.right_stick_deadzone_x_percent, 0.0..=30.0, "%");
                changed |= labeled_slider(ui, "Right Stick Vertical (Y)", &mut self.settings.deadzone.right_stick_deadzone_y_percent, 0.0..=30.0, "%");
            }

            ui.add_space(6.0);
            changed |= labeled_slider(ui, "Left Trigger Deadzone", &mut self.settings.deadzone.left_trigger_deadzone_percent, 0.0..=30.0, "%");
            changed |= labeled_slider(ui, "Right Trigger Deadzone", &mut self.settings.deadzone.right_trigger_deadzone_percent, 0.0..=30.0, "%");
            changed |= labeled_slider(ui, "Sensitivity", &mut self.settings.deadzone.sensitivity_percent, 50.0..=200.0, "%");

            ui.add_space(4.0);
            ui.horizontal(|ui| {
                changed |= ui.checkbox(&mut self.settings.deadzone.anti_deadzone_enabled, "Anti-deadzone (advanced)").changed();
                if self.settings.deadzone.anti_deadzone_enabled {
                    changed |= ui
                        .add(egui::Slider::new(&mut self.settings.deadzone.anti_deadzone_percent, 0.0..=30.0).suffix("%").trailing_fill(true))
                        .changed();
                }
            });

            if changed {
                self.save_settings();
            }
        });
    }

    fn render_test(&mut self, ui: &mut egui::Ui, snap: &BridgeSnapshot) {
        let (raw, out, _) = self.current_states(snap);
        ui.label(RichText::new("Test Controller").size(20.0).strong());
        ui.label(RichText::new("Press any button or pull a trigger — every input is copied automatically.").size(12.0).color(TEXT_SECONDARY));
        ui.add_space(12.0);

        // Two crisp aligned rows of 7 buttons each (no awkward wrapping or empty space!)
        card_compact(ui, |ui| {
            ui.label(RichText::new("BUTTONS (ALL 14 MIRRORED)").size(10.5).strong().color(TEXT_MUTED));
            ui.add_space(8.0);
            let row1 = &buttons::ALL[0..7];
            let row2 = &buttons::ALL[7..14];
            for row in [row1, row2] {
                ui.columns(7, |cols| {
                    for (i, (flag, name)) in row.iter().enumerate() {
                        let pressed = raw.has_button(*flag);
                        let fill = if pressed { SUCCESS } else { BG_INNER };
                        let stroke = if pressed { Color32::from_rgb(52, 211, 153) } else { BORDER };
                        let fg = if pressed { Color32::from_rgb(4, 30, 20) } else { TEXT_PRIMARY };
                        egui::Frame::none()
                            .fill(fill)
                            .stroke(Stroke::new(1.0_f32, stroke))
                            .rounding(6.0)
                            .inner_margin(egui::Margin::symmetric(4.0, 9.0))
                            .show(&mut cols[i], |ui| {
                                ui.set_width(ui.available_width());
                                ui.vertical_centered(|ui| {
                                    ui.label(RichText::new(*name).size(12.0).strong().color(fg));
                                });
                            });
                    }
                });
                ui.add_space(4.0);
            }
        });

        ui.add_space(12.0);

        ui.columns(2, |cols| {
            card_compact(&mut cols[0], |ui| {
                ui.label(RichText::new("REAL INPUT (FROM CONTROLLER)").size(10.5).strong().color(WARNING));
                ui.add_space(6.0);
                ui.label(RichText::new(format!("Left Stick   : {:>6}, {:>6}", raw.left_x, raw.left_y)).monospace().size(12.0));
                ui.label(RichText::new(format!("Right Stick  : {:>6}, {:>6}", raw.right_x, raw.right_y)).monospace().size(12.0));
                ui.add_space(4.0);
                trigger_bar(ui, "LT", raw.left_trigger, WARNING);
                trigger_bar(ui, "RT", raw.right_trigger, WARNING);
            });
            card_compact(&mut cols[1], |ui| {
                ui.label(RichText::new("CLEAN OUTPUT (TO GAME)").size(10.5).strong().color(ACCENT));
                ui.add_space(6.0);
                ui.label(RichText::new(format!("Left Stick   : {:>6}, {:>6}", out.left_x, out.left_y)).monospace().size(12.0));
                ui.label(RichText::new(format!("Right Stick  : {:>6}, {:>6}", out.right_x, out.right_y)).monospace().size(12.0));
                ui.add_space(4.0);
                trigger_bar(ui, "LT", out.left_trigger, ACCENT);
                trigger_bar(ui, "RT", out.right_trigger, ACCENT);
            });
        });

        ui.add_space(12.0);

        card_compact(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("RECENT ACTIVITY").size(10.5).strong().color(TEXT_MUTED));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.button("Check HidHide").clicked() {
                        self.refresh_hidhide();
                    }
                    ui.label(RichText::new(&self.hidhide_status.summary).size(11.0).color(TEXT_SECONDARY));
                });
            });
            ui.add_space(6.0);
            egui::Frame::none().fill(BG_INNER).rounding(5.0).inner_margin(8.0).show(ui, |ui| {
                ui.set_width(ui.available_width());
                if snap.logs.is_empty() {
                    ui.label(RichText::new("No events yet.").size(11.0).color(TEXT_MUTED));
                } else {
                    for line in snap.logs.iter().take(8) {
                        ui.label(RichText::new(line).monospace().size(11.0).color(TEXT_SECONDARY));
                    }
                }
            });
        });
    }

    fn render_devices(&mut self, ui: &mut egui::Ui, snap: &BridgeSnapshot) {
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(RichText::new("Controllers").size(20.0).strong());
                ui.label(RichText::new("Choose your real controller. Virtual Xbox 360 pads are always kept separate.").size(12.0).color(TEXT_SECONDARY));
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.add_enabled(!snap.is_running, egui::Button::new("Refresh List")).clicked() {
                    self.refresh_devices();
                }
            });
        });
        ui.add_space(12.0);

        card_compact(ui, |ui| {
            ui.label(RichText::new("YOUR REAL CONTROLLER").size(10.5).strong().color(ACCENT));
            ui.add_space(8.0);
            if self.physical_devices.is_empty() {
                ui.label(RichText::new("No Xbox controller detected. Plug one in and click Refresh List.").color(TEXT_SECONDARY));
            } else {
                let current_label = self
                    .selected_device()
                    .map(ControllerDevice::display_name)
                    .unwrap_or_else(|| "Select...".into());
                egui::ComboBox::from_id_salt("phys_combo")
                    .selected_text(current_label)
                    .width(ui.available_width() - 4.0)
                    .show_ui(ui, |ui| {
                        let mut new_idx = None;
                        for (i, d) in self.physical_devices.iter().enumerate() {
                            if ui.selectable_label(i == self.selected_index, d.display_name()).clicked() {
                                new_idx = Some(i);
                            }
                        }
                        if let Some(i) = new_idx {
                            self.selected_index = i;
                            self.settings.selected_device_instance_path = Some(self.physical_devices[i].instance_path.clone());
                            if let Some(slot) = self.physical_devices[i].xinput_slot {
                                self.settings.selected_x_input_slot = slot;
                            }
                            self.save_settings();
                        }
                    });

                if let Some(dev) = self.selected_device() {
                    ui.add_space(10.0);
                    ui.label(RichText::new(format!("VID / PID : {}:{}", dev.vid, dev.pid)).monospace().size(11.5).color(TEXT_SECONDARY));
                    ui.label(RichText::new(format!("HID Path  : {}", dev.instance_path)).monospace().size(11.0).color(TEXT_MUTED));
                    ui.label(
                        RichText::new(format!("USB Parent: {}", dev.usb_parent_path.as_deref().unwrap_or("Not resolved")))
                            .monospace()
                            .size(11.0)
                            .color(TEXT_MUTED),
                    );
                }
            }
        });

        ui.add_space(12.0);

        card_compact(ui, |ui| {
            ui.label(RichText::new("VIRTUAL CONTROLLERS (PROTECTED)").size(10.5).strong().color(TEXT_MUTED));
            ui.add_space(6.0);
            if self.virtual_devices.is_empty() {
                ui.label(RichText::new("None active right now — one is created automatically when you click Start.").size(12.0).color(TEXT_SECONDARY));
            } else {
                for v in &self.virtual_devices {
                    ui.label(RichText::new(&v.friendly_name).strong().size(12.5));
                    ui.label(RichText::new(&v.instance_path).monospace().size(10.5).color(TEXT_MUTED));
                    ui.add_space(4.0);
                }
            }
        });
    }

    fn render_drivers(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(RichText::new("Drivers").size(20.0).strong());
                ui.label(RichText::new("Everything Nepi DriftBridge needs to create the clean virtual controller.").size(12.0).color(TEXT_SECONDARY));
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button("Check Again").clicked() {
                    self.deps = detect_all();
                }
            });
        });
        ui.add_space(12.0);

        for dep in &self.deps {
            card_compact(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(dep.name).size(14.0).strong());
                    pill(ui, if dep.installed { "Installed" } else { "Missing" }, if dep.installed { SUCCESS } else { DANGER });
                    if dep.is_retired {
                        pill(ui, "Archived / Retired", WARNING);
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new(format!("Found: {}  •  Verified: {}", dep.detected_version, dep.verified_version))
                                .size(11.0)
                                .color(TEXT_MUTED),
                        );
                    });
                });
                ui.add_space(3.0);
                ui.label(RichText::new(&dep.status_text).size(12.0).color(TEXT_SECONDARY));
                if let Some(note) = dep.retirement_note {
                    ui.add_space(2.0);
                    ui.label(RichText::new(note).size(11.0).color(WARNING));
                }
                if !dep.official_url.is_empty() && !dep.installed {
                    ui.add_space(4.0);
                    ui.hyperlink_to("Open official release page", dep.official_url);
                }
            });
            ui.add_space(8.0);
        }
    }

    fn render_settings(&mut self, ui: &mut egui::Ui) {
        ui.label(RichText::new("Settings").size(20.0).strong());
        ui.label(RichText::new("Speed, saved preferences, and safety recovery.").size(12.0).color(TEXT_SECONDARY));
        ui.add_space(12.0);

        card_compact(ui, |ui| {
            ui.label(RichText::new("UPDATE SPEED").size(10.5).strong().color(TEXT_MUTED));
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label("Controller polling rate:");
                for hz in [250u32, 333, 500] {
                    if ui.selectable_label(self.settings.polling_rate_hz == hz, format!("{hz} Hz")).clicked() {
                        self.settings.polling_rate_hz = hz;
                        self.save_settings();
                    }
                }
            });
        });

        ui.add_space(12.0);

        card_compact(ui, |ui| {
            ui.label(RichText::new("SAVED SETTINGS").size(10.5).strong().color(TEXT_MUTED));
            ui.add_space(6.0);
            ui.label(RichText::new(self.settings_store.path.display().to_string()).monospace().size(11.0).color(TEXT_SECONDARY));
            if self.settings_store.migrated_from_legacy {
                ui.label(RichText::new("Migrated automatically from WindowsControllerBridge.").size(11.5).color(SUCCESS));
            }
        });

        ui.add_space(12.0);

        card_compact(ui, |ui| {
            ui.label(RichText::new("SAFETY NET").size(10.5).strong().color(TEXT_MUTED));
            ui.add_space(6.0);
            ui.label(
                RichText::new("Save a one-click recovery script to your Desktop. Run it anytime if your controller ever stays hidden after a crash.")
                    .size(12.0)
                    .color(TEXT_SECONDARY),
            );
            ui.add_space(8.0);
            if ui.button("Save Desktop Recovery Script").clicked() {
                self.save_desktop_recovery_script();
            }
        });
    }

    fn render_about(&mut self, ui: &mut egui::Ui) {
        ui.label(RichText::new("About Nepi DriftBridge").size(20.0).strong());
        ui.label(RichText::new("Pure Rust • Tiny Memory Footprint • Zero Manual Mapping").size(12.0).color(TEXT_SECONDARY));
        ui.add_space(12.0);

        card_compact(ui, |ui| {
            ui.label(RichText::new("Nepi DriftBridge v1.5.1").size(16.0).strong().color(ACCENT));
            ui.add_space(6.0);
            ui.label(
                RichText::new("If your Xbox controller stick drifts and makes your character walk on its own, Nepi DriftBridge filters out that unwanted movement and sends a clean virtual Xbox 360 controller to your games and scrcpy.")
                    .size(13.0)
                    .color(TEXT_PRIMARY),
            );
            ui.add_space(6.0);
            ui.label(
                RichText::new("Software filtering stops drift from showing up in games, though it does not physically repair a worn joystick.")
                    .size(12.0)
                    .color(TEXT_SECONDARY),
            );
        });

        ui.add_space(12.0);

        card_compact(ui, |ui| {
            ui.label(RichText::new("DRIVER NOTE").size(10.5).strong().color(WARNING));
            ui.add_space(6.0);
            ui.label(
                RichText::new("ViGEmBus 1.22.0 was archived in November 2023. Nepi DriftBridge keeps its virtual controller backend behind a trait so a newer maintained driver can replace it later.")
                    .size(12.0)
                    .color(TEXT_SECONDARY),
            );
        });
    }
}

fn apply_theme(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.window_fill = BG_CANVAS;
    visuals.panel_fill = BG_CANVAS;
    visuals.faint_bg_color = BG_INNER;
    visuals.extreme_bg_color = BG_SURFACE;
    visuals.widgets.noninteractive.bg_fill = BG_CARD;
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.inactive.bg_fill = BG_SURFACE;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER);
    visuals.widgets.inactive.rounding = Rounding::same(6.0);
    visuals.widgets.hovered.bg_fill = BG_SURFACE_HOVER;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, ACCENT);
    visuals.widgets.hovered.rounding = Rounding::same(6.0);
    visuals.widgets.active.bg_fill = ACCENT;
    visuals.widgets.active.rounding = Rounding::same(6.0);
    visuals.selection.bg_fill = ACCENT;
    visuals.selection.stroke = Stroke::new(1.0_f32, ACCENT_BRIGHT);
    ctx.set_visuals(visuals);

    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = Vec2::new(8.0, 5.0);
    style.spacing.slider_rail_height = 6.0;
    ctx.set_style(style);
}

fn card_compact(ui: &mut egui::Ui, body: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::none()
        .fill(BG_CARD)
        .stroke(Stroke::new(1.0_f32, BORDER))
        .rounding(Rounding::same(8.0))
        .inner_margin(egui::Margin::symmetric(14.0, 12.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            body(ui);
        });
}

fn legend_dot(ui: &mut egui::Ui, color: Color32, text: &str) {
    let (r, _) = ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
    ui.painter().circle_filled(r.center(), 4.2, color);
    ui.label(RichText::new(text).size(11.0).color(color));
}

fn mode_chip<T: PartialEq + Copy>(ui: &mut egui::Ui, target: &mut T, value: T, label: &str) -> bool {
    let selected = *target == value;
    let btn = egui::Button::new(
        RichText::new(label)
            .size(11.5)
            .strong()
            .color(if selected { TEXT_ON_ACCENT } else { TEXT_PRIMARY }),
    )
    .fill(if selected { ACCENT } else { BG_SURFACE })
    .stroke(Stroke::new(1.0_f32, if selected { ACCENT } else { BORDER }))
    .rounding(5.0);
    if ui.add(btn).clicked() {
        *target = value;
        return true;
    }
    false
}

fn tutorial_step(ui: &mut egui::Ui, number: &str, title: &str, detail: &str) {
    egui::Frame::none()
        .fill(BG_INNER)
        .stroke(Stroke::new(1.0_f32, BORDER))
        .rounding(7.0)
        .inner_margin(egui::Margin::symmetric(12.0, 10.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(Vec2::splat(26.0), Sense::hover());
                ui.painter().circle_filled(r.center(), 13.0, Color32::from_rgba_unmultiplied(229, 169, 60, 42));
                ui.painter().circle_stroke(r.center(), 13.0, Stroke::new(1.2_f32, ACCENT));
                ui.painter().text(
                    r.center(),
                    egui::Align2::CENTER_CENTER,
                    number,
                    FontId::proportional(13.0),
                    ACCENT_BRIGHT,
                );
                ui.add_space(6.0);
                ui.vertical(|ui| {
                    ui.label(RichText::new(title).size(13.0).strong().color(TEXT_PRIMARY));
                    ui.label(RichText::new(detail).size(11.5).color(TEXT_SECONDARY));
                });
            });
        });
}

fn pill(ui: &mut egui::Ui, text: &str, color: Color32) {
    egui::Frame::none()
        .fill(Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 36))
        .stroke(Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 140)))
        .rounding(4.0)
        .inner_margin(egui::Margin::symmetric(7.0, 2.0))
        .show(ui, |ui| {
            ui.label(RichText::new(text).size(10.5).strong().color(color));
        });
}

fn stage_chip(ui: &mut egui::Ui, label: &str, state: StageState) {
    let (stroke, bg, tag) = match state {
        StageState::Ok => (SUCCESS, Color32::from_rgba_unmultiplied(52, 179, 123, 24), "Ready"),
        StageState::Active => (ACCENT, Color32::from_rgba_unmultiplied(229, 169, 60, 26), "Working"),
        StageState::Failed => (DANGER, Color32::from_rgba_unmultiplied(220, 85, 85, 28), "Failed"),
        StageState::Idle => (BORDER, BG_INNER, "Waiting"),
    };
    egui::Frame::none()
        .fill(bg)
        .stroke(Stroke::new(1.1_f32, stroke))
        .rounding(6.0)
        .inner_margin(egui::Margin::symmetric(5.0, 7.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.vertical_centered(|ui| {
                ui.label(RichText::new(label).size(11.0).strong().color(TEXT_PRIMARY));
                ui.label(RichText::new(tag).size(10.0).color(if state == StageState::Idle { TEXT_MUTED } else { stroke }));
            });
        });
}

fn trigger_bar(ui: &mut egui::Ui, label: &str, value: u8, color: Color32) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(format!("{label}: {:>3}", value)).monospace().size(11.0).color(TEXT_SECONDARY));
        let frac = (value as f32) / 255.0;
        let bar = egui::ProgressBar::new(frac).fill(color).desired_height(8.0);
        ui.add(bar);
    });
}

fn labeled_slider(ui: &mut egui::Ui, label: &str, val: &mut f64, range: std::ops::RangeInclusive<f64>, suffix: &str) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.allocate_ui_with_layout(Vec2::new(185.0, 20.0), Layout::left_to_right(Align::Center), |ui| {
            ui.label(RichText::new(label).size(12.0));
        });
        ui.spacing_mut().slider_width = (ui.available_width() - 68.0).max(120.0);
        changed |= ui
            .add(egui::Slider::new(val, range).step_by(0.5).show_value(false).trailing_fill(true))
            .changed();
        ui.label(RichText::new(format!("{val:.1}{suffix}")).monospace().size(12.0).color(ACCENT_BRIGHT));
    });
    changed
}

#[allow(clippy::too_many_arguments)]
fn draw_stick(
    ui: &mut egui::Ui,
    size: f32,
    raw_x: i16,
    raw_y: i16,
    out_x: i16,
    out_y: i16,
    dz_radial: f64,
    dz_x: f64,
    dz_y: f64,
    mode: DeadzoneMode,
) {
    let desired = Vec2::new(ui.available_width(), size);
    let (rect, _) = ui.allocate_exact_size(desired, Sense::hover());
    let p = ui.painter();
    let center = rect.center();
    let radius = (rect.width().min(rect.height()) / 2.0 - 6.0).max(20.0);

    p.circle_filled(center, radius, Color32::from_rgb(20, 22, 25));
    p.circle_stroke(center, radius, Stroke::new(1.5_f32, Color32::from_rgb(66, 70, 78)));
    p.circle_stroke(center, radius * 0.5, Stroke::new(1.0_f32, Color32::from_rgb(44, 47, 53)));

    let cross = Stroke::new(1.0_f32, Color32::from_rgb(46, 49, 56));
    p.line_segment([Pos2::new(center.x - radius, center.y), Pos2::new(center.x + radius, center.y)], cross);
    p.line_segment([Pos2::new(center.x, center.y - radius), Pos2::new(center.x, center.y + radius)], cross);

    let dz_fill = Color32::from_rgba_unmultiplied(229, 169, 60, 34);
    let dz_stroke = Stroke::new(1.2_f32, Color32::from_rgba_unmultiplied(229, 169, 60, 185));
    if mode == DeadzoneMode::Radial {
        let r = radius * (dz_radial.clamp(0.0, 30.0) as f32) / 100.0;
        if r > 1.0 {
            p.circle_filled(center, r, dz_fill);
            p.circle_stroke(center, r, dz_stroke);
        }
    } else {
        let rx = radius * (dz_x.clamp(0.0, 30.0) as f32) / 100.0;
        let ry = radius * (dz_y.clamp(0.0, 30.0) as f32) / 100.0;
        if rx > 1.0 || ry > 1.0 {
            let box_rect = Rect::from_center_size(center, Vec2::new(rx * 2.0, ry * 2.0));
            p.rect_filled(box_rect, 2.0, dz_fill);
            p.rect_stroke(box_rect, 2.0, dz_stroke);
        }
    }

    let raw_pt = Pos2::new(
        center.x + (normalize_axis(raw_x) as f32) * radius,
        center.y - (normalize_axis(raw_y) as f32) * radius,
    );
    p.circle_filled(raw_pt, 4.6, Color32::from_rgb(226, 228, 233));

    let out_pt = Pos2::new(
        center.x + (normalize_axis(out_x) as f32) * radius,
        center.y - (normalize_axis(out_y) as f32) * radius,
    );
    p.line_segment([center, out_pt], Stroke::new(1.8_f32, SUCCESS));
    p.circle_filled(out_pt, 9.0, Color32::from_rgba_unmultiplied(52, 179, 123, 55));
    p.circle_filled(out_pt, 5.2, SUCCESS);
    p.circle_filled(out_pt, 2.1, Color32::from_rgb(218, 248, 234));
}
