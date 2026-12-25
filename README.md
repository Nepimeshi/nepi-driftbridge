# Nepi DriftBridge

**Stop Xbox controller stick drift in one click — pure Rust Windows app (~3.2 MB native executable).**

Nepi DriftBridge reads your real Xbox controller, filters out unwanted stick drift with a simple slider (proper radial deadzone math), and forwards a clean virtual Xbox 360 controller to your games and `scrcpy` — while automatically hiding the original controller via HidHide so games never see double input.

> **Note:** Software deadzone filtering removes unwanted drift movement in games and `scrcpy`. It does not physically repair a worn analog stick mechanism.

---

## Download (No Building Required)

Grab the latest ready-to-run Windows x64 build from **[GitHub Releases](https://github.com/Nepimeshi/nepi-driftbridge/releases/latest)**:

- **`NepiDriftBridge-v1.3.0-win64.zip`** *(recommended)* — contains `NepiDriftBridge.exe` (pure Rust) + `Recover-PhysicalController.cmd` emergency recovery script.
- **`NepiDriftBridge.exe`** — standalone executable (no `.NET` or WebView2 runtime needed).
- **`SHA256SUMS.txt`** — SHA-256 checksums for verification.

Unzip, double-click `NepiDriftBridge.exe` (approve the UAC prompt), slide **Fix Stick Drift** until the dot stays centered, click **START**, and click **Play on Phone** to open your Android phone via `scrcpy`.

---

## Screenshots

### Home — One-Click Start, Play on Phone & Simple Drift Slider
![Nepi DriftBridge Home](docs/screenshots/home.png)

### Play on Phone — Official `scrcpy` Download, Video Encoders & Full Options
![Nepi DriftBridge Play on Phone](docs/screenshots/phone.png)
![Nepi DriftBridge Play on Phone Options](docs/screenshots/phone-options.png)

### Built-In Phone Setup Tutorial (3 Easy Steps)
![Nepi DriftBridge Phone Setup Tutorial](docs/screenshots/phone-tutorial.png)

### Fine-Tune Sticks — Radial or Independent X/Y, Triggers & Sensitivity
![Nepi DriftBridge Fine-Tune Sticks](docs/screenshots/fine-tune.png)

### Test Controller — Live 14-Button & Trigger Monitor
![Nepi DriftBridge Test Controller](docs/screenshots/test-controller.png)

### Drivers — Automatic Detection & Retired-Driver Notice
![Nepi DriftBridge Drivers](docs/screenshots/drivers.png)

---

## Why We Built This

We just wanted to play a game.

A tiny amount of Xbox controller stick drift was enough to make our character move constantly in Android games.

We tried existing solutions. Each one introduced another limitation.

Instead of asking users to configure five different utilities, we decided to build one application that handles the entire controller pipeline.

Here is what we actually encountered in our setup:

1. **reWASD** — In our configuration, the required native gamepad deadzone functionality was behind a paid feature.
2. **Steam Input** — Our Steam Input configuration did not correct the controller input forwarded through `scrcpy`'s UHID gamepad path.
3. **UCR** — It successfully filtered the deadzone, but required manually mapping controller axes, triggers, and individual buttons.
4. **XOutput** — It could create a virtual Xbox controller, but required additional configuration to coordinate device visibility, deadzone processing, and application input routing.
5. **HidHide** — We encountered exclusive-access problems with its CLI and configuration client, including stale CLI processes and `Error code 0x0005: Access is denied` errors.
6. **scrcpy** — Its UHID gamepad mode forwarded physical controller input, but did not provide the per-stick deadzone processing we needed.

---

## Key Features

- **Pure Rust (`rust-app/`)**: Single **3.16 MB** native Windows x64 executable built with `eframe`/`egui` — no `.NET` runtime or WebView2 required.
- **Built-in Play on Phone (`scrcpy`)**: Automatically detects or downloads the official `Genymobile/scrcpy` Windows release from GitHub, defaults to **Gamepad on UHID** and **Keyboard & Mouse on SDK** (`--gamepad=uhid --keyboard=sdk --mouse=sdk`), exposes full **video quality & encoder** controls (`4M / 8M / 12M / 20M / 30M / 50M` + custom `1–100 Mbps`, H.264/H.265/AV1/VP8/VP9, resolution, FPS, renderer, `Detect Encoders`, buffer), **audio & voice quality** (`64K–320K`, Opus/AAC/FLAC/RAW, Game Audio/Playback/Mic/Voice Mic/Raw Mic, buffer, duplicate audio), all window/display flags + custom extra flags, `adb` phone detection, and a 3-step **Setup Tutorial** (`Plug in USB > Developer Options > USB Debugging`).
- **Built for everyone**: Open the app, slide **Fix Stick Drift** until the dot stays centered when you let go, and press **START**.
- **Zero manual button mapping**: Automatically mirrors all 14 Xbox buttons, both triggers, and both thumbsticks at 250–500 Hz.
- **Mathematically accurate radial deadzone**: Normalizes X/Y, zeroes input inside the deadzone circle, and smoothly rescales the remaining range while preserving exact direction.
- **Automatic HidHide protection**: Automatically hides the selected physical controller when you press **START** (no manual toggle needed) and restores visibility and your previous cloak state when you press **STOP**.
- **Hardened HidHide handling**: Serializes CLI calls, enforces 8 s timeouts, closes `stdin` so CLI never hangs, detects open `HidHideClient` conflicts, safely cleans up stale `HidHideCLI.exe` processes (never touches `HidHideWatchdog`), and preserves existing UCR/XOutput entries.
- **Emergency Fix**: One-click button in the sidebar + standalone [Recover-PhysicalController.cmd](scripts/Recover-PhysicalController.cmd) that runs `HidHideCLI.exe --cloak-off`.
- **Pluggable virtual backend**: Kept behind a trait (`VirtualControllerBackend`) / interface (`IVirtualControllerBackend`) so ViGEmBus can be replaced in the future.
- **Includes C# / WPF solution** (`src/`, `tests/`) with 26 automated tests alongside the primary pure Rust app (`rust-app/`).

---

## Requirements

- Windows 10 / 11 (x64)
- Administrator privileges (requested automatically via UAC manifest so `HidHideCLI.exe` can operate)
- **[ViGEmBus](https://github.com/nefarius/ViGEmBus/releases)** (verified: `1.22.0`)
- **[HidHide](https://github.com/nefarius/HidHide/releases)** + `HidHideCLI.exe` (verified: `1.5.230`)

---

## How It Works

```text
Physical Controller → XInput Capture → Radial Deadzone Filter → Virtual Xbox 360 (ViGEmBus) → HidHide Protection
```

1. Detects your connected physical Xbox controller dynamically (never hardcodes a single device).
2. Connects to ViGEmBus and creates a separate virtual Xbox 360 controller (`VID_045E&PID_028E`).
3. Verifies Windows recognizes the virtual controller.
4. Registers `NepiDriftBridge.exe` in HidHide's allowed-application list (preserving all existing entries) and verifies authorization.
5. Hides the selected physical HID device (and USB parent container when needed) — never the virtual controller.
6. Verifies physical input remains readable by Nepi DriftBridge; rolls back automatically if anything fails.
7. Mirrors the corrected controller state at 250–500 Hz. Sends neutral state and waits to reconnect if the controller is unplugged.

Stopping the bridge sends a neutral state, disconnects the virtual controller, unhides only devices added by the session, and restores your previous global HidHide cloak state.

Settings persist in `%LocalAppData%\NepiDriftBridge\settings.json` (and automatically migrate from `%LocalAppData%\WindowsControllerBridge\settings.json` without deleting the legacy backup).

---

## Build From Source (Pure Rust)

```powershell
# Prerequisites: Rust MSVC toolchain (https://rustup.rs)
cd rust-app

# Run unit tests
cargo test

# Build optimized native executable (~3.16 MB)
cargo build --release
```

The built executable will be at `rust-app/target/release/NepiDriftBridge.exe`.

### Legacy C# / WPF Solution

```powershell
dotnet test
dotnet build -c Release
```

---

## Emergency Recovery

If a crash or power loss ever leaves your physical controller hidden:

1. Click **Emergency Fix** in the bottom-left sidebar of Nepi DriftBridge.
2. Or run [scripts/Recover-PhysicalController.cmd](scripts/Recover-PhysicalController.cmd) (self-elevates and runs `HidHideCLI.exe --cloak-off`).
3. Or in Administrator PowerShell:
   ```powershell
   & "C:\Program Files\Nefarius Software Solutions\HidHide\x64\HidHideCLI.exe" --cloak-off
   ```

---

## Troubleshooting

- **`Error code 0x0005: Access is denied`**: HidHide's control device only allows one process at a time. Close **HidHide Configuration Client** (`HidHideClient.exe`) and run Nepi DriftBridge as Administrator.
- **Double inputs in `joy.cpl` or `scrcpy`**: Make sure the bridge is started (**START**) and all 5 pipeline steps show green.
- **Controller disconnected while playing**: Wait a moment after plugging it back in — Nepi DriftBridge sends a neutral state while disconnected and resumes automatically on reconnect.

---

## Driver Retirement Notice

**ViGEmBus `1.22.0` is archived and retired.** Its upstream repository was archived in November 2023 and is no longer actively maintained. Nepi DriftBridge keeps ViGEmBus isolated behind a pluggable backend trait/interface so a maintained virtual gamepad driver can replace it in the future.

---

## Dependencies & Official Sources

- [ViGEmBus Releases (Archived)](https://github.com/nefarius/ViGEmBus/releases)
- [HidHide Releases](https://github.com/nefarius/HidHide/releases)
- [HidHide CLI Documentation](https://docs.nefarius.at/projects/HidHide/CLI-Usage/)
- Rust crates: `eframe` / `egui`, `vigem-client`, `windows-sys`, `serde`, `serde_json`, `sha2`, `hex`, `image`, `winresource`

---

## Known Limitations

- Windows x64 only; requires Administrator elevation for HidHide control.
- ViGEmBus is retired upstream.
- Only XInput controllers are currently read for physical input.
- Tested hardware scope: Xbox/XInput controller (`VID_045E&PID_02FF` / USB parent `VID_20D6&PID_2028`) with ViGEmBus `1.22.0` and HidHide `1.5.230`. Other controllers are discovered dynamically.
