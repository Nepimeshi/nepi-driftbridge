using System.Collections.ObjectModel;
using System.IO;
using System.Windows;
using System.Windows.Threading;
using WindowsControllerBridge.App.Infrastructure;
using WindowsControllerBridge.Core.Bridge;
using WindowsControllerBridge.Core.Deadzone;
using WindowsControllerBridge.Core.Dependencies;
using WindowsControllerBridge.Core.Devices;
using WindowsControllerBridge.Core.HidHide;
using WindowsControllerBridge.Core.Input;
using WindowsControllerBridge.Core.Models;
using WindowsControllerBridge.Core.Settings;
using WindowsControllerBridge.Core.Virtual;

namespace WindowsControllerBridge.App.ViewModels;

public sealed class ButtonIndicatorViewModel : ObservableObject
{
    private bool _isPressed;
    public string Name { get; init; } = string.Empty;
    public ControllerButtons Flag { get; init; }

    public bool IsPressed
    {
        get => _isPressed;
        set => SetProperty(ref _isPressed, value);
    }
}

public sealed class MainViewModel : ObservableObject, IDisposable
{
    private readonly IPhysicalControllerInput _input;
    private readonly IDeviceDiscoveryService _discovery;
    private readonly IHidHideService _hidHide;
    private readonly IDependencyService _dependenciesService;
    private readonly ISettingsStore _settingsStore;
    private readonly ControllerBridgeService _bridge;
    private readonly Dispatcher _dispatcher;
    private readonly DispatcherTimer _idleMonitorTimer;
    private readonly AppSettings _settings;

    private string _activePage = "Dashboard";
    private PhysicalControllerDevice? _selectedDevice;
    private bool _isRunning;
    private BridgeLifecycleState _lifecycleState = BridgeLifecycleState.Stopped;
    private PipelineSnapshot _pipeline = PipelineSnapshot.Idle;
    private bool _physicalConnected;
    private bool _receivingInput;
    private bool _virtualCreated;
    private bool _virtualVerified;
    private bool _hidHideEnabled;
    private bool _hidHideAvailable;
    private bool _isAdministrator;
    private double _measuredPollingHz;
    private string _stageMessage = "Bridge stopped";
    private string? _lastError;
    private ControllerState _physicalState = ControllerState.Neutral;
    private ControllerState _virtualState = ControllerState.Neutral;
    private string _hidHideStatusSummary = "Checking...";
    private string _driverStatusSummary = "ViGEmBus (ready)";
    private string _dependencyStatusBanner = string.Empty;
    private bool _isInstallingDependencies;

    public ObservableCollection<PhysicalControllerDevice> Controllers { get; } = [];
    public ObservableCollection<PhysicalControllerDevice> VirtualControllers { get; } = [];
    public ObservableCollection<DependencyInfo> Dependencies { get; } = [];
    public ObservableCollection<ButtonIndicatorViewModel> Buttons { get; } = [];
    public ObservableCollection<string> EventLog { get; } = [];

    public int[] PollingRates { get; } = [250, 333, 500];

    public AsyncRelayCommand StartStopCommand { get; }
    public RelayCommand RefreshDevicesCommand { get; }
    public RelayCommand ResetDeadzonesCommand { get; }
    public AsyncRelayCommand EmergencyRecoverCommand { get; }
    public RelayCommand SaveDesktopRecoveryScriptCommand { get; }
    public AsyncRelayCommand RefreshHidHideStatusCommand { get; }
    public AsyncRelayCommand RefreshDependenciesCommand { get; }
    public AsyncRelayCommand InstallMissingDependenciesCommand { get; }

    public MainViewModel()
    {
        _dispatcher = Application.Current?.Dispatcher ?? Dispatcher.CurrentDispatcher;
        _input = new XInputControllerInput();
        _discovery = new WindowsDeviceDiscoveryService(_input);
        _hidHide = new HidHideCliService();
        _dependenciesService = new WindowsDependencyService();
        _settingsStore = new JsonSettingsStore();
        _settings = _settingsStore.Load();

        var virtualBackend = new ViGEmVirtualControllerBackend();
        _bridge = new ControllerBridgeService(_input, virtualBackend, _discovery, _hidHide);
        _bridge.LogMessage += OnBridgeLog;
        _bridge.StatusChanged += OnBridgeStatusChanged;

        _hidHideAvailable = _hidHide.IsAvailable;
        _isAdministrator = ControllerBridgeService.IsProcessAdministrator();

        InitButtonIndicators();

        StartStopCommand = new AsyncRelayCommand(ToggleBridgeAsync);
        RefreshDevicesCommand = new RelayCommand(RefreshDevices);
        ResetDeadzonesCommand = new RelayCommand(ResetDeadzones);
        EmergencyRecoverCommand = new AsyncRelayCommand(EmergencyRecoverAsync);
        SaveDesktopRecoveryScriptCommand = new RelayCommand(SaveDesktopRecoveryScript);
        RefreshHidHideStatusCommand = new AsyncRelayCommand(RefreshHidHideStatusAsync);
        RefreshDependenciesCommand = new AsyncRelayCommand(RefreshDependenciesAsync);
        InstallMissingDependenciesCommand = new AsyncRelayCommand(InstallMissingDependenciesAsync, () => !_isInstallingDependencies);

        _idleMonitorTimer = new DispatcherTimer(DispatcherPriority.Background, _dispatcher)
        {
            Interval = TimeSpan.FromMilliseconds(50),
        };
        _idleMonitorTimer.Tick += OnIdleMonitorTick;
        _idleMonitorTimer.Start();

        if (_settingsStore.MigratedFromLegacy)
        {
            AddLog("Migrated existing settings safely from WindowsControllerBridge to Nepi DriftBridge.");
        }

        RefreshDevices();
        _ = RefreshHidHideStatusAsync();
        _ = RefreshDependenciesAsync();

        if (!_isAdministrator)
        {
            AddLog("Warning: Not running as Administrator. HidHide operations require elevation.");
        }
    }

    // Navigation
    public string ActivePage
    {
        get => _activePage;
        set => SetProperty(ref _activePage, value);
    }

    public bool NavDashboard { get => ActivePage == "Dashboard"; set { if (value) ActivePage = "Dashboard"; OnNavChanged(); } }
    public bool NavDeadzone { get => ActivePage == "Deadzone"; set { if (value) ActivePage = "Deadzone"; OnNavChanged(); } }
    public bool NavDiagnostics { get => ActivePage == "Diagnostics"; set { if (value) ActivePage = "Diagnostics"; OnNavChanged(); } }
    public bool NavDevices { get => ActivePage == "Devices"; set { if (value) ActivePage = "Devices"; OnNavChanged(); } }
    public bool NavDependencies { get => ActivePage == "Dependencies"; set { if (value) ActivePage = "Dependencies"; OnNavChanged(); } }
    public bool NavSettings { get => ActivePage == "Settings"; set { if (value) ActivePage = "Settings"; OnNavChanged(); } }
    public bool NavAbout { get => ActivePage == "About"; set { if (value) ActivePage = "About"; OnNavChanged(); } }

    private void OnNavChanged()
    {
        OnPropertyChanged(nameof(NavDashboard));
        OnPropertyChanged(nameof(NavDeadzone));
        OnPropertyChanged(nameof(NavDiagnostics));
        OnPropertyChanged(nameof(NavDevices));
        OnPropertyChanged(nameof(NavDependencies));
        OnPropertyChanged(nameof(NavSettings));
        OnPropertyChanged(nameof(NavAbout));
    }

    // Identity & settings info
    public string AppVersion => "1.0.0";
    public string SettingsFilePath => _settingsStore.SettingsFilePath;
    public string LegacySettingsNote => _settingsStore.MigratedFromLegacy
        ? "Settings were automatically migrated from WindowsControllerBridge."
        : "Using Nepi DriftBridge configuration store.";

    public PhysicalControllerDevice? SelectedDevice
    {
        get => _selectedDevice;
        set
        {
            if (SetProperty(ref _selectedDevice, value))
            {
                _settings.SelectedDeviceInstancePath = value?.DeviceInstancePath;
                if (value?.XInputSlot.HasValue == true)
                {
                    _settings.SelectedXInputSlot = value.XInputSlot.Value;
                }

                PersistSettings();
                OnPropertyChanged(nameof(SelectedDeviceName));
                OnPropertyChanged(nameof(SelectedDeviceVidPid));
                OnPropertyChanged(nameof(SelectedDeviceHidPath));
                OnPropertyChanged(nameof(SelectedDeviceUsbParentPath));
            }
        }
    }

    public string SelectedDeviceName => SelectedDevice?.FriendlyName ?? "No physical controller selected";
    public string SelectedDeviceVidPid =>
        SelectedDevice is not null && !string.IsNullOrEmpty(SelectedDevice.Vid)
            ? $"VID_{SelectedDevice.Vid} : PID_{SelectedDevice.Pid}"
            : "N/A";
    public string SelectedDeviceHidPath => SelectedDevice?.DeviceInstancePath ?? "None";
    public string SelectedDeviceUsbParentPath => SelectedDevice?.UsbParentInstancePath ?? "Not resolved";

    public bool IsRunning
    {
        get => _isRunning;
        private set
        {
            if (SetProperty(ref _isRunning, value))
            {
                OnPropertyChanged(nameof(StartStopButtonText));
                OnPropertyChanged(nameof(CanChangeDevice));
            }
        }
    }

    public bool CanChangeDevice => !IsRunning;
    public string StartStopButtonText => IsRunning ? "STOP BRIDGE" : "START BRIDGE";

    public BridgeLifecycleState LifecycleState
    {
        get => _lifecycleState;
        private set
        {
            if (SetProperty(ref _lifecycleState, value))
            {
                OnPropertyChanged(nameof(LifecycleStatusLabel));
            }
        }
    }

    public string LifecycleStatusLabel => LifecycleState switch
    {
        BridgeLifecycleState.Initializing => "Initializing...",
        BridgeLifecycleState.ControllerConnected => "Controller connected",
        BridgeLifecycleState.VirtualControllerCreated => "Virtual controller created",
        BridgeLifecycleState.OriginalControllerHidden => "Original controller hidden",
        BridgeLifecycleState.Active => "Bridge active",
        BridgeLifecycleState.ErrorRecoveryRequired => "Error / recovery required",
        _ => "Bridge stopped",
    };

    public PipelineSnapshot Pipeline
    {
        get => _pipeline;
        private set => SetProperty(ref _pipeline, value);
    }

    public bool PhysicalConnected
    {
        get => _physicalConnected;
        private set
        {
            if (SetProperty(ref _physicalConnected, value))
            {
                OnPropertyChanged(nameof(PhysicalStatusText));
            }
        }
    }

    public bool ReceivingInput
    {
        get => _receivingInput;
        private set
        {
            if (SetProperty(ref _receivingInput, value))
            {
                OnPropertyChanged(nameof(PollingStatusText));
            }
        }
    }

    public bool VirtualCreated
    {
        get => _virtualCreated;
        private set
        {
            if (SetProperty(ref _virtualCreated, value))
            {
                OnPropertyChanged(nameof(VirtualStatusText));
            }
        }
    }

    public bool VirtualVerified
    {
        get => _virtualVerified;
        private set
        {
            if (SetProperty(ref _virtualVerified, value))
            {
                OnPropertyChanged(nameof(VirtualVerifiedText));
            }
        }
    }

    public bool HidHideEnabled
    {
        get => _hidHideEnabled;
        private set
        {
            if (SetProperty(ref _hidHideEnabled, value))
            {
                OnPropertyChanged(nameof(HidHideStatusText));
            }
        }
    }

    public bool HidHideAvailable
    {
        get => _hidHideAvailable;
        private set => SetProperty(ref _hidHideAvailable, value);
    }

    public bool IsAdministrator
    {
        get => _isAdministrator;
        private set => SetProperty(ref _isAdministrator, value);
    }

    public double MeasuredPollingHz
    {
        get => _measuredPollingHz;
        private set
        {
            if (SetProperty(ref _measuredPollingHz, value))
            {
                OnPropertyChanged(nameof(PollingStatusText));
            }
        }
    }

    public string PhysicalStatusText => PhysicalConnected ? "Connected" : "Disconnected";
    public string VirtualStatusText => VirtualCreated ? "Xbox 360 Active" : "Not Created";
    public string VirtualVerifiedText => VirtualVerified ? "Recognized by Windows" : "Waiting for bridge";
    public string HidHideStatusText => HidHideEnabled ? "Protected (Hidden)" : (HidHideAvailable ? "Standby" : "Not Found");
    public string PollingStatusText => IsRunning
        ? (ReceivingInput ? $"{MeasuredPollingHz:0} Hz" : "Waiting reconnect")
        : (PhysicalConnected ? "Live preview" : "Idle");

    public string StageMessage
    {
        get => _stageMessage;
        private set => SetProperty(ref _stageMessage, value);
    }

    public string? LastError
    {
        get => _lastError;
        private set
        {
            if (SetProperty(ref _lastError, value))
            {
                OnPropertyChanged(nameof(HasError));
            }
        }
    }

    public bool HasError => !string.IsNullOrEmpty(LastError);

    public string HidHideStatusSummary
    {
        get => _hidHideStatusSummary;
        private set => SetProperty(ref _hidHideStatusSummary, value);
    }

    public string DriverStatusSummary
    {
        get => _driverStatusSummary;
        private set => SetProperty(ref _driverStatusSummary, value);
    }

    public string DependencyStatusBanner
    {
        get => _dependencyStatusBanner;
        private set => SetProperty(ref _dependencyStatusBanner, value);
    }

    public bool HasMissingDependencies => Dependencies.Any(d => !d.IsInstalled);

    public int PollingRateHz
    {
        get => _settings.PollingRateHz;
        set
        {
            var clamped = Math.Clamp(value, 125, 500);
            if (_settings.PollingRateHz != clamped)
            {
                _settings.PollingRateHz = clamped;
                _bridge.UpdatePollingRate(clamped);
                OnPropertyChanged();
                PersistSettings();
            }
        }
    }

    // Deadzone properties
    public double LeftStickDeadzonePercent
    {
        get => _settings.Deadzone.LeftStickDeadzonePercent;
        set
        {
            var clamped = Math.Clamp(Math.Round(value, 1), 0.0, 30.0);
            if (Math.Abs(_settings.Deadzone.LeftStickDeadzonePercent - clamped) > 0.001)
            {
                _settings.Deadzone.LeftStickDeadzonePercent = clamped;
                NotifyDeadzoneChanged();
            }
        }
    }

    public double RightStickDeadzonePercent
    {
        get => _settings.Deadzone.RightStickDeadzonePercent;
        set
        {
            var clamped = Math.Clamp(Math.Round(value, 1), 0.0, 30.0);
            if (Math.Abs(_settings.Deadzone.RightStickDeadzonePercent - clamped) > 0.001)
            {
                _settings.Deadzone.RightStickDeadzonePercent = clamped;
                NotifyDeadzoneChanged();
            }
        }
    }

    public double LeftTriggerDeadzonePercent
    {
        get => _settings.Deadzone.LeftTriggerDeadzonePercent;
        set
        {
            var clamped = Math.Clamp(Math.Round(value, 1), 0.0, 30.0);
            if (Math.Abs(_settings.Deadzone.LeftTriggerDeadzonePercent - clamped) > 0.001)
            {
                _settings.Deadzone.LeftTriggerDeadzonePercent = clamped;
                NotifyDeadzoneChanged();
            }
        }
    }

    public double RightTriggerDeadzonePercent
    {
        get => _settings.Deadzone.RightTriggerDeadzonePercent;
        set
        {
            var clamped = Math.Clamp(Math.Round(value, 1), 0.0, 30.0);
            if (Math.Abs(_settings.Deadzone.RightTriggerDeadzonePercent - clamped) > 0.001)
            {
                _settings.Deadzone.RightTriggerDeadzonePercent = clamped;
                NotifyDeadzoneChanged();
            }
        }
    }

    public double LeftStickDeadzoneXPercent
    {
        get => _settings.Deadzone.LeftStickDeadzoneXPercent;
        set
        {
            var clamped = Math.Clamp(Math.Round(value, 1), 0.0, 30.0);
            if (Math.Abs(_settings.Deadzone.LeftStickDeadzoneXPercent - clamped) > 0.001)
            {
                _settings.Deadzone.LeftStickDeadzoneXPercent = clamped;
                NotifyDeadzoneChanged();
            }
        }
    }

    public double LeftStickDeadzoneYPercent
    {
        get => _settings.Deadzone.LeftStickDeadzoneYPercent;
        set
        {
            var clamped = Math.Clamp(Math.Round(value, 1), 0.0, 30.0);
            if (Math.Abs(_settings.Deadzone.LeftStickDeadzoneYPercent - clamped) > 0.001)
            {
                _settings.Deadzone.LeftStickDeadzoneYPercent = clamped;
                NotifyDeadzoneChanged();
            }
        }
    }

    public double RightStickDeadzoneXPercent
    {
        get => _settings.Deadzone.RightStickDeadzoneXPercent;
        set
        {
            var clamped = Math.Clamp(Math.Round(value, 1), 0.0, 30.0);
            if (Math.Abs(_settings.Deadzone.RightStickDeadzoneXPercent - clamped) > 0.001)
            {
                _settings.Deadzone.RightStickDeadzoneXPercent = clamped;
                NotifyDeadzoneChanged();
            }
        }
    }

    public double RightStickDeadzoneYPercent
    {
        get => _settings.Deadzone.RightStickDeadzoneYPercent;
        set
        {
            var clamped = Math.Clamp(Math.Round(value, 1), 0.0, 30.0);
            if (Math.Abs(_settings.Deadzone.RightStickDeadzoneYPercent - clamped) > 0.001)
            {
                _settings.Deadzone.RightStickDeadzoneYPercent = clamped;
                NotifyDeadzoneChanged();
            }
        }
    }

    public DeadzoneMode DeadzoneMode => _settings.Deadzone.Mode;

    public bool IsRadialMode
    {
        get => _settings.Deadzone.Mode == DeadzoneMode.Radial;
        set
        {
            if (value && _settings.Deadzone.Mode != DeadzoneMode.Radial)
            {
                _settings.Deadzone.Mode = DeadzoneMode.Radial;
                NotifyModeChanged();
            }
        }
    }

    public bool IsIndependentMode
    {
        get => _settings.Deadzone.Mode == DeadzoneMode.Independent;
        set
        {
            if (value && _settings.Deadzone.Mode != DeadzoneMode.Independent)
            {
                _settings.Deadzone.Mode = DeadzoneMode.Independent;
                NotifyModeChanged();
            }
        }
    }

    public bool AntiDeadzoneEnabled
    {
        get => _settings.Deadzone.AntiDeadzoneEnabled;
        set
        {
            if (_settings.Deadzone.AntiDeadzoneEnabled != value)
            {
                _settings.Deadzone.AntiDeadzoneEnabled = value;
                OnPropertyChanged();
                NotifyDeadzoneChanged();
            }
        }
    }

    public double AntiDeadzonePercent
    {
        get => _settings.Deadzone.AntiDeadzonePercent;
        set
        {
            var clamped = Math.Clamp(Math.Round(value, 1), 0.0, 30.0);
            if (Math.Abs(_settings.Deadzone.AntiDeadzonePercent - clamped) > 0.001)
            {
                _settings.Deadzone.AntiDeadzonePercent = clamped;
                NotifyDeadzoneChanged();
            }
        }
    }

    public double SensitivityPercent
    {
        get => _settings.Deadzone.SensitivityPercent;
        set
        {
            var clamped = Math.Clamp(Math.Round(value, 0), 50.0, 200.0);
            if (Math.Abs(_settings.Deadzone.SensitivityPercent - clamped) > 0.001)
            {
                _settings.Deadzone.SensitivityPercent = clamped;
                NotifyDeadzoneChanged();
            }
        }
    }

    // Live state readouts
    public short PhysLX => _physicalState.LeftThumbX;
    public short PhysLY => _physicalState.LeftThumbY;
    public short PhysRX => _physicalState.RightThumbX;
    public short PhysRY => _physicalState.RightThumbY;
    public byte PhysLT => _physicalState.LeftTrigger;
    public byte PhysRT => _physicalState.RightTrigger;

    public short VirtLX => _virtualState.LeftThumbX;
    public short VirtLY => _virtualState.LeftThumbY;
    public short VirtRX => _virtualState.RightThumbX;
    public short VirtRY => _virtualState.RightThumbY;
    public byte VirtLT => _virtualState.LeftTrigger;
    public byte VirtRT => _virtualState.RightTrigger;

    public double LeftPhysicalMagnitude => ComputeMagnitudePercent(PhysLX, PhysLY);
    public double LeftVirtualMagnitude => ComputeMagnitudePercent(VirtLX, VirtLY);
    public double RightPhysicalMagnitude => ComputeMagnitudePercent(PhysRX, PhysRY);
    public double RightVirtualMagnitude => ComputeMagnitudePercent(VirtRX, VirtRY);

    public bool IsLeftStickFiltering => (PhysLX != 0 || PhysLY != 0) && VirtLX == 0 && VirtLY == 0;
    public bool IsRightStickFiltering => (PhysRX != 0 || PhysRY != 0) && VirtRX == 0 && VirtRY == 0;

    public string LeftFilterStatus => IsLeftStickFiltering ? "DRIFT FILTERED → 0" : (VirtLX != 0 || VirtLY != 0 ? "Passing corrected vector" : "Centered");
    public string RightFilterStatus => IsRightStickFiltering ? "DRIFT FILTERED → 0" : (VirtRX != 0 || VirtRY != 0 ? "Passing corrected vector" : "Centered");

    public void RefreshDevices()
    {
        var previousPath = SelectedDevice?.DeviceInstancePath ?? _settings.SelectedDeviceInstancePath;
        var discovered = _discovery.EnumerateControllers();
        var virtuals = _discovery.EnumerateVirtualControllers();

        Controllers.Clear();
        foreach (var dev in discovered.Where(d => !d.IsVirtualXbox360))
        {
            Controllers.Add(dev);
        }

        VirtualControllers.Clear();
        foreach (var v in virtuals)
        {
            VirtualControllers.Add(v);
        }

        SelectedDevice = Controllers.FirstOrDefault(d =>
                !string.IsNullOrEmpty(previousPath)
                && string.Equals(d.DeviceInstancePath, previousPath, StringComparison.OrdinalIgnoreCase))
            ?? Controllers.FirstOrDefault(d => d.IsKnownPhysicalHint)
            ?? Controllers.FirstOrDefault();

        AddLog($"Discovered {Controllers.Count} physical controller(s) and {VirtualControllers.Count} virtual device(s).");
    }

    private async Task ToggleBridgeAsync()
    {
        if (IsRunning)
        {
            await _bridge.StopAsync();
            DriverStatusSummary = "ViGEmBus (disconnected)";
            RefreshDevices();
            await RefreshHidHideStatusAsync();
            return;
        }

        try
        {
            LastError = null;
            // Automatic hiding is always enabled — no manual toggle.
            await _bridge.StartAsync(
                SelectedDevice,
                _settings.SelectedXInputSlot,
                hidePhysicalController: true,
                _settings.Deadzone,
                PollingRateHz);

            DriverStatusSummary = "ViGEmBus (active — virtual Xbox 360 verified)";
            RefreshDevices();
            await RefreshHidHideStatusAsync();
        }
        catch (Exception ex)
        {
            LastError = ex.Message;
            DriverStatusSummary = "ViGEmBus (stopped after rollback)";
            AddLog($"Start Bridge failed: {ex.Message}");
            await RefreshHidHideStatusAsync();
        }
    }

    private void ResetDeadzones()
    {
        var defaults = DeadzoneSettings.CreateDefault();
        _settings.Deadzone = defaults;
        _bridge.UpdateDeadzoneSettings(defaults);
        PersistSettings();

        OnPropertyChanged(nameof(LeftStickDeadzonePercent));
        OnPropertyChanged(nameof(RightStickDeadzonePercent));
        OnPropertyChanged(nameof(LeftTriggerDeadzonePercent));
        OnPropertyChanged(nameof(RightTriggerDeadzonePercent));
        OnPropertyChanged(nameof(LeftStickDeadzoneXPercent));
        OnPropertyChanged(nameof(LeftStickDeadzoneYPercent));
        OnPropertyChanged(nameof(RightStickDeadzoneXPercent));
        OnPropertyChanged(nameof(RightStickDeadzoneYPercent));
        OnPropertyChanged(nameof(DeadzoneMode));
        OnPropertyChanged(nameof(IsRadialMode));
        OnPropertyChanged(nameof(IsIndependentMode));
        OnPropertyChanged(nameof(AntiDeadzoneEnabled));
        OnPropertyChanged(nameof(AntiDeadzonePercent));
        OnPropertyChanged(nameof(SensitivityPercent));

        AddLog("Deadzone Studio settings reset to defaults.");
    }

    private async Task EmergencyRecoverAsync()
    {
        try
        {
            await _bridge.EmergencyRecoverAsync();
            LastError = null;
            await RefreshHidHideStatusAsync();
            MessageBox.Show(
                "Emergency recovery completed. HidHide cloaking has been disabled (--cloak-off) and your physical controller should be visible again.",
                "Nepi DriftBridge — Emergency Recovery",
                MessageBoxButton.OK,
                MessageBoxImage.Information);
        }
        catch (Exception ex)
        {
            LastError = $"Recovery failed: {ex.Message}";
            AddLog(LastError);
            MessageBox.Show(
                $"Recovery encountered an error:\n{ex.Message}\n\nYou can also run Recover-PhysicalController.cmd as Administrator.",
                "Nepi DriftBridge — Recovery Error",
                MessageBoxButton.OK,
                MessageBoxImage.Error);
        }
    }

    private void SaveDesktopRecoveryScript()
    {
        try
        {
            var desktop = Environment.GetFolderPath(Environment.SpecialFolder.DesktopDirectory);
            var targetPath = Path.Combine(desktop, "Recover-PhysicalController.cmd");
            File.WriteAllText(targetPath, GetRecoveryScriptContent());
            AddLog($"Saved emergency recovery script to: {targetPath}");
            MessageBox.Show(
                $"Saved emergency recovery script to:\n{targetPath}",
                "Nepi DriftBridge",
                MessageBoxButton.OK,
                MessageBoxImage.Information);
        }
        catch (Exception ex)
        {
            AddLog($"Failed to save recovery script: {ex.Message}");
        }
    }

    private async Task RefreshHidHideStatusAsync()
    {
        var exePath = Environment.ProcessPath ?? string.Empty;
        var status = await _hidHide.GetStatusAsync(exePath);

        _dispatcher.Invoke(() =>
        {
            HidHideAvailable = status.IsAvailable;
            if (!status.IsAvailable)
            {
                HidHideStatusSummary = "HidHideCLI.exe not found";
            }
            else if (!string.IsNullOrEmpty(status.ErrorMessage))
            {
                HidHideStatusSummary = status.ErrorMessage;
            }
            else
            {
                var cloak = status.IsCloakingEnabled ? "Cloak ON" : "Cloak OFF";
                var wl = status.IsCurrentAppWhitelisted ? "App authorized" : "Not yet authorized";
                HidHideStatusSummary = $"{cloak} | {wl} | {status.WhitelistedApplications.Count} app(s) | {status.HiddenDevices.Count} hidden device(s)";
            }
        });
    }

    private async Task RefreshDependenciesAsync()
    {
        var items = await _dependenciesService.DetectAllAsync();
        _dispatcher.Invoke(() =>
        {
            Dependencies.Clear();
            foreach (var item in items)
            {
                Dependencies.Add(item);
            }

            OnPropertyChanged(nameof(HasMissingDependencies));
            var missing = items.Count(d => !d.IsInstalled);
            DependencyStatusBanner = missing == 0
                ? "All required dependencies are installed."
                : $"{missing} missing dependency item(s) detected.";
        });
    }

    private async Task InstallMissingDependenciesAsync()
    {
        var missing = Dependencies.Where(d => d.CanInstall).ToList();
        if (missing.Count == 0)
        {
            DependencyStatusBanner = "All required dependencies are already installed.";
            return;
        }

        _isInstallingDependencies = true;
        InstallMissingDependenciesCommand.RaiseCanExecuteChanged();
        try
        {
            var progress = new Progress<string>(msg => _dispatcher.BeginInvoke(() =>
            {
                DependencyStatusBanner = msg;
                AddLog(msg);
            }));

            var restartRequired = false;
            foreach (var dep in missing)
            {
                // Avoid running the HidHide installer twice if both driver and CLI are missing.
                if (dep.Kind == DependencyKind.HidHideCli && missing.Any(m => m.Kind == DependencyKind.HidHideDriver))
                {
                    continue;
                }

                var result = await _dependenciesService.DownloadAndInstallAsync(
                    dep,
                    confirmDriverInstall: d => _dispatcher.InvokeAsync(() =>
                    {
                        var retiredNote = d.IsRetired && !string.IsNullOrEmpty(d.RetirementNote)
                            ? $"\n\nNote: {d.RetirementNote}"
                            : string.Empty;

                        var answer = MessageBox.Show(
                            $"Nepi DriftBridge wants to download and install the following kernel driver from the official Nefarius GitHub release:\n\n" +
                            $"• {d.Name} (v{d.LatestVerifiedVersion})\n" +
                            $"• Source: {d.DownloadUrl}\n" +
                            $"• Expected Publisher: {d.ExpectedPublisher}{retiredNote}\n\n" +
                            $"Proceed with installation?",
                            "Approve Third-Party Driver Installation",
                            MessageBoxButton.YesNo,
                            MessageBoxImage.Warning);
                        return answer == MessageBoxResult.Yes;
                    }).Task,
                    progress: progress);

                AddLog(result.Message);
                DependencyStatusBanner = result.Message;
                restartRequired |= result.RequiresRestart;
            }

            await RefreshDependenciesAsync();
            await RefreshHidHideStatusAsync();

            if (restartRequired)
            {
                MessageBox.Show(
                    "One or more drivers require a Windows restart to finish activating.",
                    "Restart Required",
                    MessageBoxButton.OK,
                    MessageBoxImage.Information);
            }
        }
        finally
        {
            _isInstallingDependencies = false;
            InstallMissingDependenciesCommand.RaiseCanExecuteChanged();
        }
    }

    private void OnIdleMonitorTick(object? sender, EventArgs e)
    {
        if (IsRunning)
        {
            return;
        }

        var slot = SelectedDevice?.XInputSlot ?? _settings.SelectedXInputSlot;
        if (_input.TryGetState(slot, out var raw))
        {
            var processed = DeadzoneProcessor.Process(raw, _settings.Deadzone);
            PhysicalConnected = true;
            ReceivingInput = false;
            UpdateLiveStates(raw, processed);
        }
        else
        {
            PhysicalConnected = false;
            ReceivingInput = false;
            UpdateLiveStates(ControllerState.Neutral, ControllerState.Neutral);
        }
    }

    private void OnBridgeStatusChanged(BridgeStatusSnapshot snapshot)
    {
        _dispatcher.BeginInvoke(() =>
        {
            IsRunning = snapshot.IsRunning;
            LifecycleState = snapshot.LifecycleState;
            Pipeline = snapshot.Pipeline;
            PhysicalConnected = snapshot.PhysicalConnected;
            ReceivingInput = snapshot.ReceivingInput;
            VirtualCreated = snapshot.VirtualCreated;
            VirtualVerified = snapshot.VirtualVerified;
            HidHideEnabled = snapshot.HidHideEnabled;
            HidHideAvailable = snapshot.HidHideAvailable;
            IsAdministrator = snapshot.IsAdministrator;
            MeasuredPollingHz = snapshot.MeasuredPollingHz;
            StageMessage = snapshot.StageMessage;
            LastError = snapshot.LastError;
            UpdateLiveStates(snapshot.PhysicalState, snapshot.VirtualState);
        });
    }

    private void UpdateLiveStates(ControllerState physical, ControllerState virt)
    {
        _physicalState = physical;
        _virtualState = virt;

        OnPropertyChanged(nameof(PhysLX));
        OnPropertyChanged(nameof(PhysLY));
        OnPropertyChanged(nameof(PhysRX));
        OnPropertyChanged(nameof(PhysRY));
        OnPropertyChanged(nameof(PhysLT));
        OnPropertyChanged(nameof(PhysRT));

        OnPropertyChanged(nameof(VirtLX));
        OnPropertyChanged(nameof(VirtLY));
        OnPropertyChanged(nameof(VirtRX));
        OnPropertyChanged(nameof(VirtRY));
        OnPropertyChanged(nameof(VirtLT));
        OnPropertyChanged(nameof(VirtRT));

        OnPropertyChanged(nameof(LeftPhysicalMagnitude));
        OnPropertyChanged(nameof(LeftVirtualMagnitude));
        OnPropertyChanged(nameof(RightPhysicalMagnitude));
        OnPropertyChanged(nameof(RightVirtualMagnitude));
        OnPropertyChanged(nameof(IsLeftStickFiltering));
        OnPropertyChanged(nameof(IsRightStickFiltering));
        OnPropertyChanged(nameof(LeftFilterStatus));
        OnPropertyChanged(nameof(RightFilterStatus));

        foreach (var btn in Buttons)
        {
            btn.IsPressed = physical.HasButton(btn.Flag);
        }
    }

    private static double ComputeMagnitudePercent(short x, short y)
    {
        var nx = DeadzoneProcessor.NormalizeAxis(x);
        var ny = DeadzoneProcessor.NormalizeAxis(y);
        return Math.Min(100.0, Math.Sqrt((nx * nx) + (ny * ny)) * 100.0);
    }

    private void NotifyDeadzoneChanged()
    {
        _bridge.UpdateDeadzoneSettings(_settings.Deadzone);
        PersistSettings();
        OnPropertyChanged(nameof(LeftStickDeadzonePercent));
        OnPropertyChanged(nameof(RightStickDeadzonePercent));
        OnPropertyChanged(nameof(LeftTriggerDeadzonePercent));
        OnPropertyChanged(nameof(RightTriggerDeadzonePercent));
        OnPropertyChanged(nameof(LeftStickDeadzoneXPercent));
        OnPropertyChanged(nameof(LeftStickDeadzoneYPercent));
        OnPropertyChanged(nameof(RightStickDeadzoneXPercent));
        OnPropertyChanged(nameof(RightStickDeadzoneYPercent));
        OnPropertyChanged(nameof(AntiDeadzonePercent));
        OnPropertyChanged(nameof(SensitivityPercent));
    }

    private void NotifyModeChanged()
    {
        _bridge.UpdateDeadzoneSettings(_settings.Deadzone);
        PersistSettings();
        OnPropertyChanged(nameof(DeadzoneMode));
        OnPropertyChanged(nameof(IsRadialMode));
        OnPropertyChanged(nameof(IsIndependentMode));
    }

    private void PersistSettings()
    {
        try
        {
            _settingsStore.Save(_settings);
        }
        catch (Exception ex)
        {
            AddLog($"Failed to save settings: {ex.Message}");
        }
    }

    private void OnBridgeLog(string message) => _dispatcher.BeginInvoke(() => AddLog(message, true));

    private void AddLog(string message, bool alreadyTimestamped = false)
    {
        var line = alreadyTimestamped ? message : $"[{DateTime.Now:HH:mm:ss}] {message}";
        EventLog.Insert(0, line);
        while (EventLog.Count > 200)
        {
            EventLog.RemoveAt(EventLog.Count - 1);
        }
    }

    private void InitButtonIndicators()
    {
        var mapping = new (string Name, ControllerButtons Flag)[]
        {
            ("A", ControllerButtons.A), ("B", ControllerButtons.B),
            ("X", ControllerButtons.X), ("Y", ControllerButtons.Y),
            ("LB", ControllerButtons.LeftShoulder), ("RB", ControllerButtons.RightShoulder),
            ("Back", ControllerButtons.Back), ("Start", ControllerButtons.Start),
            ("L3", ControllerButtons.LeftThumb), ("R3", ControllerButtons.RightThumb),
            ("D-Up", ControllerButtons.DPadUp), ("D-Down", ControllerButtons.DPadDown),
            ("D-Left", ControllerButtons.DPadLeft), ("D-Right", ControllerButtons.DPadRight),
        };

        foreach (var (name, flag) in mapping)
        {
            Buttons.Add(new ButtonIndicatorViewModel { Name = name, Flag = flag });
        }
    }

    public static string GetRecoveryScriptContent() => """
        @echo off
        setlocal
        echo Nepi DriftBridge - Emergency HidHide Recovery
        echo Controller Deadzone Correction ^& Virtual Gamepad Bridge
        echo.

        net session >nul 2>&1
        if %errorlevel% neq 0 (
            echo Requesting Administrator privileges...
            powershell -NoProfile -Command "Start-Process -FilePath '%~f0' -Verb RunAs"
            exit /b
        )

        set "HH1=C:\Program Files\Nefarius Software Solutions\HidHide\x64\HidHideCLI.exe"
        set "HH2=C:\Program Files\Nefarius Software Solutions\HidHide\HidHideCLI.exe"
        set "HH3=C:\Program Files (x86)\Nefarius Software Solutions\HidHide\HidHideCLI.exe"

        if exist "%HH1%" (
            "%HH1%" --cloak-off
            goto done
        )
        if exist "%HH2%" (
            "%HH2%" --cloak-off
            goto done
        )
        if exist "%HH3%" (
            "%HH3%" --cloak-off
            goto done
        )

        echo ERROR: HidHideCLI.exe was not found in standard installation paths.
        pause
        exit /b 1

        :done
        echo.
        echo Done! HidHide cloaking has been disabled (--cloak-off).
        echo Your physical controller should now be visible to Windows and all apps.
        pause
        """;

    public void ShutdownSafe()
    {
        _idleMonitorTimer.Stop();
        try
        {
            _bridge.StopAsync().GetAwaiter().GetResult();
        }
        catch
        {
            // Ensure exit never hangs.
        }
    }

    public void Dispose()
    {
        _idleMonitorTimer.Stop();
        _bridge.LogMessage -= OnBridgeLog;
        _bridge.StatusChanged -= OnBridgeStatusChanged;
        _bridge.Dispose();
    }
}
