namespace WindowsControllerBridge.Core.Models;

/// <summary>
/// Bitmask matching the XInput wButtons layout so button states mirror 1:1.
/// </summary>
[Flags]
public enum ControllerButtons : ushort
{
    None = 0x0000,
    DPadUp = 0x0001,
    DPadDown = 0x0002,
    DPadLeft = 0x0004,
    DPadRight = 0x0008,
    Start = 0x0010,
    Back = 0x0020,
    LeftThumb = 0x0040,
    RightThumb = 0x0080,
    LeftShoulder = 0x0100,
    RightShoulder = 0x0200,
    A = 0x1000,
    B = 0x2000,
    X = 0x4000,
    Y = 0x8000,
}

public readonly record struct ControllerState(
    bool IsConnected,
    uint PacketNumber,
    ControllerButtons Buttons,
    byte LeftTrigger,
    byte RightTrigger,
    short LeftThumbX,
    short LeftThumbY,
    short RightThumbX,
    short RightThumbY)
{
    public static ControllerState Neutral { get; } = new(
        IsConnected: false,
        PacketNumber: 0,
        Buttons: ControllerButtons.None,
        LeftTrigger: 0,
        RightTrigger: 0,
        LeftThumbX: 0,
        LeftThumbY: 0,
        RightThumbX: 0,
        RightThumbY: 0);

    public bool HasButton(ControllerButtons button) => (Buttons & button) == button;
}

public enum DeadzoneMode
{
    Radial = 0,
    Independent = 1,
}

public sealed class DeadzoneSettings
{
    public double LeftStickDeadzonePercent { get; set; } = 10.0;
    public double RightStickDeadzonePercent { get; set; } = 0.0;
    public double LeftTriggerDeadzonePercent { get; set; } = 0.0;
    public double RightTriggerDeadzonePercent { get; set; } = 0.0;

    public DeadzoneMode Mode { get; set; } = DeadzoneMode.Radial;

    // Advanced independent X/Y deadzones (0-30%).
    public double LeftStickDeadzoneXPercent { get; set; } = 10.0;
    public double LeftStickDeadzoneYPercent { get; set; } = 10.0;
    public double RightStickDeadzoneXPercent { get; set; } = 0.0;
    public double RightStickDeadzoneYPercent { get; set; } = 0.0;

    public bool AntiDeadzoneEnabled { get; set; } = false;
    public double AntiDeadzonePercent { get; set; } = 0.0;
    public double SensitivityPercent { get; set; } = 100.0;

    public DeadzoneSettings Clone() => new()
    {
        LeftStickDeadzonePercent = LeftStickDeadzonePercent,
        RightStickDeadzonePercent = RightStickDeadzonePercent,
        LeftTriggerDeadzonePercent = LeftTriggerDeadzonePercent,
        RightTriggerDeadzonePercent = RightTriggerDeadzonePercent,
        Mode = Mode,
        LeftStickDeadzoneXPercent = LeftStickDeadzoneXPercent,
        LeftStickDeadzoneYPercent = LeftStickDeadzoneYPercent,
        RightStickDeadzoneXPercent = RightStickDeadzoneXPercent,
        RightStickDeadzoneYPercent = RightStickDeadzoneYPercent,
        AntiDeadzoneEnabled = AntiDeadzoneEnabled,
        AntiDeadzonePercent = AntiDeadzonePercent,
        SensitivityPercent = SensitivityPercent,
    };

    public static DeadzoneSettings CreateDefault() => new();
}

public sealed class AppSettings
{
    public DeadzoneSettings Deadzone { get; set; } = DeadzoneSettings.CreateDefault();
    public string? SelectedDeviceInstancePath { get; set; }
    public int SelectedXInputSlot { get; set; } = 0;
    public bool HidePhysicalController { get; set; } = false;
    public int PollingRateHz { get; set; } = 250;
}

public sealed record PhysicalControllerDevice(
    string DeviceInstancePath,
    string? UsbParentInstancePath,
    string FriendlyName,
    string Vid,
    string Pid,
    int? XInputSlot,
    bool IsConnected,
    bool IsVirtualXbox360,
    bool IsKnownPhysicalHint)
{
    public string DisplayName
    {
        get
        {
            var slotLabel = XInputSlot.HasValue ? $"Slot {XInputSlot.Value}" : "HID";
            var hint = IsKnownPhysicalHint ? " [Detected Xbox]" : string.Empty;
            var vidPid = !string.IsNullOrEmpty(Vid) && !string.IsNullOrEmpty(Pid)
                ? $" ({Vid}:{Pid})"
                : string.Empty;
            return $"{FriendlyName}{vidPid} - {slotLabel}{hint}";
        }
    }
}

public enum BridgeLifecycleState
{
    Stopped = 0,
    Initializing = 1,
    ControllerConnected = 2,
    VirtualControllerCreated = 3,
    OriginalControllerHidden = 4,
    Active = 5,
    ErrorRecoveryRequired = 6,
}

public enum PipelineStageState
{
    Idle = 0,
    Pending = 1,
    Active = 2,
    Succeeded = 3,
    Failed = 4,
}

public sealed record PipelineSnapshot(
    PipelineStageState PhysicalController,
    PipelineStageState InputCapture,
    PipelineStageState DeadzoneProcessing,
    PipelineStageState VirtualXbox360,
    PipelineStageState HidHideProtection)
{
    public static PipelineSnapshot Idle { get; } = new(
        PipelineStageState.Idle,
        PipelineStageState.Idle,
        PipelineStageState.Idle,
        PipelineStageState.Idle,
        PipelineStageState.Idle);
}

public sealed record BridgeStatusSnapshot(
    bool IsRunning,
    BridgeLifecycleState LifecycleState,
    PipelineSnapshot Pipeline,
    bool PhysicalConnected,
    bool ReceivingInput,
    bool VirtualCreated,
    bool VirtualVerified,
    bool HidHideEnabled,
    bool HidHideAvailable,
    bool IsAdministrator,
    double MeasuredPollingHz,
    string StageMessage,
    string? LastError,
    ControllerState PhysicalState,
    ControllerState VirtualState,
    string? ActiveHidPath,
    string? ActiveUsbParentPath,
    DateTimeOffset Timestamp);

public sealed record HidHideStatusSnapshot(
    bool IsAvailable,
    string? CliPath,
    bool IsCloakingEnabled,
    bool IsInverseEnabled,
    IReadOnlyList<string> WhitelistedApplications,
    IReadOnlyList<string> HiddenDevices,
    bool IsCurrentAppWhitelisted,
    string? ErrorMessage);
