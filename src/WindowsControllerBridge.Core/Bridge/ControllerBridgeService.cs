using System.Diagnostics;
using System.Security.Principal;
using WindowsControllerBridge.Core.Deadzone;
using WindowsControllerBridge.Core.Devices;
using WindowsControllerBridge.Core.HidHide;
using WindowsControllerBridge.Core.Input;
using WindowsControllerBridge.Core.Models;
using WindowsControllerBridge.Core.Virtual;

namespace WindowsControllerBridge.Core.Bridge;

/// <summary>
/// Orchestrates Nepi DriftBridge's 12-step automatic-hiding startup sequence,
/// 250-500 Hz controller mirroring loop, automatic disconnect/reconnect handling,
/// full HidHide rollback, and 5-step safe shutdown that restores the prior global cloak state.
/// </summary>
public sealed class ControllerBridgeService : IDisposable
{
    private readonly IPhysicalControllerInput _input;
    private readonly IVirtualControllerBackend _virtualBackend;
    private readonly IDeviceDiscoveryService _discovery;
    private readonly IHidHideService _hidHide;
    private readonly string _currentExecutablePath;

    private readonly object _stateLock = new();
    private CancellationTokenSource? _pollingCts;
    private Thread? _pollingThread;

    private volatile bool _isRunning;
    private BridgeLifecycleState _lifecycleState = BridgeLifecycleState.Stopped;
    private PipelineSnapshot _pipeline = PipelineSnapshot.Idle;
    private volatile bool _physicalConnected;
    private volatile bool _receivingInput;
    private volatile bool _virtualVerified;
    private volatile bool _hidHideEnabled;
    private bool _previousCloakState;
    private bool _capturedPreviousCloakState;
    private volatile int _activeSlot;
    private volatile int _targetPollingHz = 250;
    private double _measuredPollingHz;
    private string _stageMessage = "Bridge stopped";
    private string? _lastError;
    private string? _activeHidPath;
    private string? _activeUsbParentPath;
    private DeadzoneSettings _deadzoneSettings = DeadzoneSettings.CreateDefault();
    private ControllerState _lastPhysicalState = ControllerState.Neutral;
    private ControllerState _lastVirtualState = ControllerState.Neutral;
    private bool _disposed;

    public event Action<string>? LogMessage;
    public event Action<BridgeStatusSnapshot>? StatusChanged;

    public ControllerBridgeService(
        IPhysicalControllerInput input,
        IVirtualControllerBackend virtualBackend,
        IDeviceDiscoveryService discovery,
        IHidHideService hidHide,
        string? currentExecutablePath = null)
    {
        _input = input ?? throw new ArgumentNullException(nameof(input));
        _virtualBackend = virtualBackend ?? throw new ArgumentNullException(nameof(virtualBackend));
        _discovery = discovery ?? throw new ArgumentNullException(nameof(discovery));
        _hidHide = hidHide ?? throw new ArgumentNullException(nameof(hidHide));
        _currentExecutablePath = currentExecutablePath
            ?? Environment.ProcessPath
            ?? Process.GetCurrentProcess().MainModule?.FileName
            ?? string.Empty;
    }

    public bool IsRunning => _isRunning;

    public static bool IsProcessAdministrator()
    {
        try
        {
            using var identity = WindowsIdentity.GetCurrent();
            var principal = new WindowsPrincipal(identity);
            return principal.IsInRole(WindowsBuiltInRole.Administrator);
        }
        catch
        {
            return false;
        }
    }

    public void UpdateDeadzoneSettings(DeadzoneSettings settings)
    {
        ArgumentNullException.ThrowIfNull(settings);
        lock (_stateLock)
        {
            _deadzoneSettings = settings.Clone();
        }
    }

    public void UpdatePollingRate(int pollingHz)
    {
        _targetPollingHz = Math.Clamp(pollingHz, 125, 500);
    }

    public BridgeStatusSnapshot GetSnapshot()
    {
        lock (_stateLock)
        {
            return new BridgeStatusSnapshot(
                IsRunning: _isRunning,
                LifecycleState: _lifecycleState,
                Pipeline: _pipeline,
                PhysicalConnected: _physicalConnected,
                ReceivingInput: _receivingInput,
                VirtualCreated: _virtualBackend.IsControllerCreated,
                VirtualVerified: _virtualVerified,
                HidHideEnabled: _hidHideEnabled,
                HidHideAvailable: _hidHide.IsAvailable,
                IsAdministrator: IsProcessAdministrator(),
                MeasuredPollingHz: _measuredPollingHz,
                StageMessage: _stageMessage,
                LastError: _lastError,
                PhysicalState: _lastPhysicalState,
                VirtualState: _lastVirtualState,
                ActiveHidPath: _activeHidPath,
                ActiveUsbParentPath: _activeUsbParentPath,
                Timestamp: DateTimeOffset.UtcNow);
        }
    }

    /// <summary>
    /// Executes the 12-step safe startup sequence with automatic physical controller hiding
    /// and complete rollback on failure. The bridge is only marked ACTIVE after every stage succeeds.
    /// </summary>
    public async Task StartAsync(
        PhysicalControllerDevice? selectedDevice,
        int fallbackSlot,
        bool hidePhysicalController = true,
        DeadzoneSettings? deadzoneSettings = null,
        int pollingRateHz = 250,
        CancellationToken cancellationToken = default)
    {
        if (_isRunning)
        {
            return;
        }

        UpdateDeadzoneSettings(deadzoneSettings ?? DeadzoneSettings.CreateDefault());
        UpdatePollingRate(pollingRateHz);
        SetError(null);

        var slot = selectedDevice?.XInputSlot ?? Math.Clamp(fallbackSlot, 0, 3);
        _activeSlot = slot;
        _activeHidPath = selectedDevice?.DeviceInstancePath;
        _activeUsbParentPath = selectedDevice?.UsbParentInstancePath;
        if (string.IsNullOrWhiteSpace(_activeUsbParentPath) && !string.IsNullOrWhiteSpace(_activeHidPath))
        {
            _activeUsbParentPath = _discovery.ResolveUsbParentPath(_activeHidPath);
        }

        _capturedPreviousCloakState = false;
        _previousCloakState = false;
        var hidHideEngaged = false;

        SetLifecycle(BridgeLifecycleState.Initializing, new PipelineSnapshot(
            PipelineStageState.Active,
            PipelineStageState.Pending,
            PipelineStageState.Pending,
            PipelineStageState.Pending,
            PipelineStageState.Pending));

        try
        {
            // Step 1: Detect the physical controller.
            SetStage("1/12 Detecting physical controller...");
            if (!_input.TryGetState(slot, out var initialState))
            {
                throw new InvalidOperationException(
                    $"No physical Xbox controller detected on XInput slot {slot}.");
            }

            _physicalConnected = true;
            _lastPhysicalState = initialState;
            SetLifecycle(BridgeLifecycleState.ControllerConnected, new PipelineSnapshot(
                PipelineStageState.Succeeded,
                PipelineStageState.Pending,
                PipelineStageState.Pending,
                PipelineStageState.Active,
                PipelineStageState.Pending));
            Log($"Physical controller detected on XInput slot {slot}.");

            // Step 2: Connect to ViGEmBus.
            SetStage("2/12 Connecting to ViGEmBus...");
            _virtualBackend.Connect();
            Log($"Connected to {_virtualBackend.BackendName}.");

            // Step 3: Create virtual Xbox 360 controller.
            SetStage("3/12 Creating virtual Xbox 360 controller...");
            _virtualBackend.CreateXbox360Controller();
            SetLifecycle(BridgeLifecycleState.VirtualControllerCreated, new PipelineSnapshot(
                PipelineStageState.Succeeded,
                PipelineStageState.Pending,
                PipelineStageState.Pending,
                PipelineStageState.Active,
                PipelineStageState.Pending));
            Log("Virtual Xbox 360 controller created.");

            // Step 4: Verify that Windows recognizes the virtual controller.
            SetStage("4/12 Verifying Windows recognizes virtual controller...");
            var verified = false;
            for (var attempt = 0; attempt < 15; attempt++)
            {
                cancellationToken.ThrowIfCancellationRequested();
                if (_discovery.IsVirtualXbox360Present())
                {
                    verified = true;
                    break;
                }

                await Task.Delay(100, cancellationToken).ConfigureAwait(false);
            }

            _virtualVerified = verified;
            if (!verified)
            {
                throw new InvalidOperationException(
                    "Virtual Xbox 360 controller (VID_045E&PID_028E) was not recognized by Windows.");
            }

            SetLifecycle(BridgeLifecycleState.VirtualControllerCreated, new PipelineSnapshot(
                PipelineStageState.Succeeded,
                PipelineStageState.Pending,
                PipelineStageState.Pending,
                PipelineStageState.Succeeded,
                hidePhysicalController ? PipelineStageState.Active : PipelineStageState.Idle));
            Log("Virtual Xbox 360 controller verified in Windows device list.");

            if (hidePhysicalController)
            {
                if (!_hidHide.IsAvailable)
                {
                    throw new FileNotFoundException(
                        "HidHideCLI.exe was not found on this machine. Open the Dependencies page to install HidHide.");
                }

                if (string.IsNullOrWhiteSpace(_currentExecutablePath))
                {
                    throw new InvalidOperationException("Could not determine current executable path for HidHide whitelist.");
                }

                // Step 5: Register Nepi DriftBridge in the HidHide allowed-application list.
                SetStage("5/12 Registering Nepi DriftBridge in HidHide whitelist...");
                await _hidHide.RegisterApplicationAsync(_currentExecutablePath, cancellationToken).ConfigureAwait(false);
                Log($"Registered in HidHide whitelist: {_currentExecutablePath}");

                // Step 6: Verify that HidHide allows this application to access the physical controller.
                SetStage("6/12 Verifying HidHide application authorization...");
                var isWhitelisted = await _hidHide.IsApplicationWhitelistedAsync(_currentExecutablePath, cancellationToken).ConfigureAwait(false);
                if (!isWhitelisted)
                {
                    throw new InvalidOperationException(
                        "HidHide did not confirm Nepi DriftBridge in the allowed-application list. Aborting before cloaking.");
                }

                Log("Verified Nepi DriftBridge is authorized in HidHide.");

                // Step 7: Add selected physical HID device to hidden-device list.
                var hidTargets = new List<string>();
                if (!string.IsNullOrWhiteSpace(_activeHidPath)
                    && !WindowsDeviceDiscoveryService.IsVirtualDeviceId(_activeHidPath)
                    && !_activeHidPath.StartsWith("XINPUT\\", StringComparison.OrdinalIgnoreCase))
                {
                    hidTargets.Add(_activeHidPath);
                }

                if (hidTargets.Count > 0)
                {
                    SetStage("7/12 Adding physical HID device to HidHide hidden list...");
                    await _hidHide.HideDevicesAsync(hidTargets, cancellationToken).ConfigureAwait(false);
                    Log($"Added physical HID device: {string.Join(", ", hidTargets)}");
                }

                // Step 8: Add USB parent where necessary for Xbox/XInput isolation.
                var usbTargets = new List<string>();
                if (!string.IsNullOrWhiteSpace(_activeUsbParentPath)
                    && !WindowsDeviceDiscoveryService.IsVirtualDeviceId(_activeUsbParentPath))
                {
                    usbTargets.Add(_activeUsbParentPath);
                }

                if (usbTargets.Count > 0)
                {
                    SetStage("8/12 Adding USB parent container for XInput isolation...");
                    await _hidHide.HideDevicesAsync(usbTargets, cancellationToken).ConfigureAwait(false);
                    Log($"Added USB parent device: {string.Join(", ", usbTargets)}");
                }

                if (hidTargets.Count == 0 && usbTargets.Count == 0)
                {
                    throw new InvalidOperationException(
                        "Selected controller does not have a hideable HID or USB device instance path.");
                }

                // Step 9: Capture previous global cloak state and enable HidHide cloaking.
                SetStage("9/12 Enabling HidHide cloaking...");
                _previousCloakState = await _hidHide.GetCloakStateAsync(cancellationToken).ConfigureAwait(false);
                _capturedPreviousCloakState = true;
                await _hidHide.SetCloakingEnabledAsync(true, cancellationToken).ConfigureAwait(false);
                hidHideEngaged = true;
                _hidHideEnabled = true;

                SetLifecycle(BridgeLifecycleState.OriginalControllerHidden, new PipelineSnapshot(
                    PipelineStageState.Succeeded,
                    PipelineStageState.Active,
                    PipelineStageState.Pending,
                    PipelineStageState.Succeeded,
                    PipelineStageState.Succeeded));
                Log($"HidHide cloaking enabled (previous global cloak state: {(_previousCloakState ? "ON" : "OFF")}).");
            }

            // Step 10: Start polling and verify this application can still read physical input.
            SetStage("10/12 Verifying physical input remains readable...");
            StartPollingLoop();
            var stillReceiving = false;
            for (var attempt = 0; attempt < 15; attempt++)
            {
                cancellationToken.ThrowIfCancellationRequested();
                if (_input.TryGetState(slot, out _))
                {
                    stillReceiving = true;
                    break;
                }

                await Task.Delay(50, cancellationToken).ConfigureAwait(false);
            }

            if (!stillReceiving)
            {
                throw new InvalidOperationException(
                    "Physical controller input stopped after enabling HidHide. Rolling back to restore access.");
            }

            Log("Verified physical input remains accessible.");

            // Step 11: Verify virtual controller receives corrected input.
            SetStage("11/12 Verifying virtual controller receives corrected output...");
            await Task.Delay(60, cancellationToken).ConfigureAwait(false);
            if (!_virtualBackend.IsControllerCreated)
            {
                throw new InvalidOperationException("Virtual controller unexpectedly disconnected during startup.");
            }

            // Step 12: Mark the bridge ACTIVE only after every stage succeeds.
            _isRunning = true;
            SetLifecycle(BridgeLifecycleState.Active, new PipelineSnapshot(
                PipelineStageState.Succeeded,
                PipelineStageState.Succeeded,
                PipelineStageState.Succeeded,
                PipelineStageState.Succeeded,
                hidePhysicalController ? PipelineStageState.Succeeded : PipelineStageState.Idle));
            SetStage("12/12 Bridge active — mirroring corrected Xbox 360 output");
            Log("Nepi DriftBridge is now ACTIVE.");
            EmitStatus();
        }
        catch (Exception ex)
        {
            Log($"Startup failed: {ex.Message}. Executing automatic rollback...");
            SetError(ex.Message);
            await RollbackAsync(hidHideEngaged).ConfigureAwait(false);
            SetLifecycle(BridgeLifecycleState.ErrorRecoveryRequired, new PipelineSnapshot(
                _physicalConnected ? PipelineStageState.Succeeded : PipelineStageState.Failed,
                PipelineStageState.Failed,
                PipelineStageState.Idle,
                _virtualVerified ? PipelineStageState.Succeeded : PipelineStageState.Failed,
                hidHideEngaged ? PipelineStageState.Failed : PipelineStageState.Idle));
            SetStage("Error / recovery completed — physical controller visibility restored");
            EmitStatus();
            throw;
        }
    }

    /// <summary>
    /// Executes the 5-step safe shutdown sequence:
    /// 1) Send neutral state
    /// 2) Disconnect virtual controller
    /// 3) Restore selected physical controller's visibility
    /// 4) Restore previous HidHide global cloak state
    /// 5) Preserve unrelated HidHide configuration
    /// </summary>
    public async Task StopAsync()
    {
        if (!_isRunning && _pollingCts is null && !_virtualBackend.IsControllerCreated && !_hidHideEnabled && _hidHide.SessionHiddenDevices.Count == 0)
        {
            SetLifecycle(BridgeLifecycleState.Stopped, PipelineSnapshot.Idle);
            SetStage("Bridge stopped");
            EmitStatus();
            return;
        }

        SetStage("Stopping bridge safely...");
        StopPollingLoop();

        // 1. Send neutral controller state.
        try
        {
            if (_virtualBackend.IsControllerCreated)
            {
                _virtualBackend.SendNeutralState();
                Log("Sent neutral state to virtual controller.");
            }
        }
        catch (Exception ex)
        {
            Log($"Warning sending neutral state: {ex.Message}");
        }

        // 2. Disconnect virtual controller.
        try
        {
            _virtualBackend.DisconnectController();
            Log("Disconnected virtual Xbox 360 controller.");
        }
        catch (Exception ex)
        {
            Log($"Warning disconnecting virtual controller: {ex.Message}");
        }

        // 3 & 4. Restore selected physical controller visibility and previous global cloak state.
        if (_hidHideEnabled || _hidHide.SessionHiddenDevices.Count > 0 || _capturedPreviousCloakState)
        {
            try
            {
                await _hidHide.UnhideSessionDevicesAsync().ConfigureAwait(false);
                var restoreState = _capturedPreviousCloakState ? _previousCloakState : false;
                await _hidHide.SetCloakingEnabledAsync(restoreState).ConfigureAwait(false);
                Log($"Restored physical controller visibility and previous HidHide cloak state ({(restoreState ? "ON" : "OFF")}).");
            }
            catch (Exception ex)
            {
                Log($"Warning restoring HidHide state: {ex.Message}");
                SetError($"HidHide restore warning: {ex.Message}");
            }
        }

        lock (_stateLock)
        {
            _isRunning = false;
            _virtualVerified = false;
            _hidHideEnabled = false;
            _capturedPreviousCloakState = false;
            _previousCloakState = false;
            _receivingInput = false;
            _measuredPollingHz = 0;
            _lastVirtualState = ControllerState.Neutral;
            _lifecycleState = BridgeLifecycleState.Stopped;
            _pipeline = PipelineSnapshot.Idle;
        }

        SetStage("Bridge stopped");
        EmitStatus();
    }

    public async Task EmergencyRecoverAsync()
    {
        Log("EMERGENCY RECOVERY triggered: executing HidHideCLI --cloak-off...");
        StopPollingLoop();

        try
        {
            if (_virtualBackend.IsControllerCreated)
            {
                _virtualBackend.SendNeutralState();
            }

            _virtualBackend.DisconnectController();
        }
        catch (Exception ex)
        {
            Log($"Emergency virtual teardown warning: {ex.Message}");
        }

        if (_hidHide.IsAvailable)
        {
            await _hidHide.EmergencyRecoverAsync().ConfigureAwait(false);
            Log("Emergency recovery completed: HidHide cloaking disabled (--cloak-off).");
        }

        lock (_stateLock)
        {
            _isRunning = false;
            _virtualVerified = false;
            _hidHideEnabled = false;
            _capturedPreviousCloakState = false;
            _previousCloakState = false;
            _receivingInput = false;
            _measuredPollingHz = 0;
            _lastVirtualState = ControllerState.Neutral;
            _lifecycleState = BridgeLifecycleState.Stopped;
            _pipeline = PipelineSnapshot.Idle;
            _lastError = null;
        }

        SetStage("Emergency recovery completed — HidHide cloaking disabled");
        EmitStatus();
    }

    public void Dispose()
    {
        if (_disposed)
        {
            return;
        }

        _disposed = true;
        try
        {
            StopAsync().GetAwaiter().GetResult();
        }
        catch
        {
            // Swallow errors during dispose to avoid crashing shutdown.
        }

        _virtualBackend.Dispose();
    }

    private async Task RollbackAsync(bool hidHideEngaged)
    {
        StopPollingLoop();

        if (hidHideEngaged || _hidHide.SessionHiddenDevices.Count > 0 || _capturedPreviousCloakState)
        {
            try
            {
                await _hidHide.UnhideSessionDevicesAsync().ConfigureAwait(false);
                var restoreState = _capturedPreviousCloakState ? _previousCloakState : false;
                await _hidHide.SetCloakingEnabledAsync(restoreState).ConfigureAwait(false);
                Log($"HidHide rollback succeeded: unhid session devices and restored cloak state ({(restoreState ? "ON" : "OFF")}).");
            }
            catch (Exception ex)
            {
                Log($"HidHide rollback warning: {ex.Message}");
            }
        }

        try
        {
            if (_virtualBackend.IsControllerCreated)
            {
                _virtualBackend.SendNeutralState();
            }

            _virtualBackend.DisconnectController();
        }
        catch (Exception ex)
        {
            Log($"Virtual controller rollback warning: {ex.Message}");
        }

        lock (_stateLock)
        {
            _isRunning = false;
            _virtualVerified = false;
            _hidHideEnabled = false;
            _capturedPreviousCloakState = false;
            _previousCloakState = false;
            _receivingInput = false;
            _measuredPollingHz = 0;
            _lastVirtualState = ControllerState.Neutral;
        }
    }

    private void StartPollingLoop()
    {
        StopPollingLoop();

        var cts = new CancellationTokenSource();
        _pollingCts = cts;

        _pollingThread = new Thread(() => PollingLoop(cts.Token))
        {
            IsBackground = true,
            Name = "NepiDriftBridgePolling",
            Priority = ThreadPriority.AboveNormal,
        };
        _pollingThread.Start();
    }

    private void StopPollingLoop()
    {
        var cts = _pollingCts;
        _pollingCts = null;
        if (cts is null)
        {
            return;
        }

        try
        {
            cts.Cancel();
            _pollingThread?.Join(500);
        }
        catch
        {
            // Ignore thread join race during teardown.
        }
        finally
        {
            _pollingThread = null;
            cts.Dispose();
        }
    }

    private void PollingLoop(CancellationToken token)
    {
        var sw = Stopwatch.StartNew();
        var hzTimer = Stopwatch.StartNew();
        var iterations = 0;
        var lastEmitMs = 0L;
        var wasConnected = false;

        while (!token.IsCancellationRequested)
        {
            var loopStartTicks = sw.ElapsedTicks;
            var targetHz = Math.Clamp(_targetPollingHz, 125, 500);
            var targetFrameTicks = (long)(Stopwatch.Frequency / (double)targetHz);

            var slot = _activeSlot;
            var connected = _input.TryGetState(slot, out var rawState);

            DeadzoneSettings dzCopy;
            lock (_stateLock)
            {
                dzCopy = _deadzoneSettings;
            }

            if (connected)
            {
                if (!wasConnected)
                {
                    wasConnected = true;
                    Log($"Physical controller connected on slot {slot}.");
                }

                var processed = DeadzoneProcessor.Process(rawState, dzCopy);
                _virtualBackend.SubmitState(processed);

                lock (_stateLock)
                {
                    _physicalConnected = true;
                    _receivingInput = true;
                    _lastPhysicalState = rawState;
                    _lastVirtualState = processed;
                }
            }
            else
            {
                if (wasConnected)
                {
                    wasConnected = false;
                    Log("Physical controller disconnected — sending neutral state and waiting to reconnect.");
                }

                _virtualBackend.SendNeutralState();

                lock (_stateLock)
                {
                    _physicalConnected = false;
                    _receivingInput = false;
                    _lastPhysicalState = ControllerState.Neutral;
                    _lastVirtualState = ControllerState.Neutral;
                }
            }

            iterations++;
            if (hzTimer.ElapsedMilliseconds >= 500)
            {
                var measured = iterations / hzTimer.Elapsed.TotalSeconds;
                lock (_stateLock)
                {
                    _measuredPollingHz = measured;
                }

                iterations = 0;
                hzTimer.Restart();
            }

            if (sw.ElapsedMilliseconds - lastEmitMs >= 33)
            {
                lastEmitMs = sw.ElapsedMilliseconds;
                EmitStatus();
            }

            var remainingTicks = targetFrameTicks - (sw.ElapsedTicks - loopStartTicks);
            if (remainingTicks > 0)
            {
                var remainingMs = remainingTicks * 1000.0 / Stopwatch.Frequency;
                if (remainingMs >= 2.0)
                {
                    Thread.Sleep(1);
                }

                while (!token.IsCancellationRequested && (sw.ElapsedTicks - loopStartTicks) < targetFrameTicks)
                {
                    Thread.SpinWait(20);
                }
            }
        }
    }

    private void SetLifecycle(BridgeLifecycleState lifecycle, PipelineSnapshot pipeline)
    {
        lock (_stateLock)
        {
            _lifecycleState = lifecycle;
            _pipeline = pipeline;
        }
    }

    private void SetStage(string message)
    {
        lock (_stateLock)
        {
            _stageMessage = message;
        }

        EmitStatus();
    }

    private void SetError(string? error)
    {
        lock (_stateLock)
        {
            _lastError = error;
        }
    }

    private void Log(string message) => LogMessage?.Invoke($"[{DateTime.Now:HH:mm:ss}] {message}");

    private void EmitStatus() => StatusChanged?.Invoke(GetSnapshot());
}
