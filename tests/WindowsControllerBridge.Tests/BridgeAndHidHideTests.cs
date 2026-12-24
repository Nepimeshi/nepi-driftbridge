using WindowsControllerBridge.Core.Bridge;
using WindowsControllerBridge.Core.Devices;
using WindowsControllerBridge.Core.HidHide;
using WindowsControllerBridge.Core.Input;
using WindowsControllerBridge.Core.Models;
using WindowsControllerBridge.Core.Virtual;
using Xunit;

namespace WindowsControllerBridge.Tests;

public sealed class BridgeAndHidHideTests
{
    private const string PhysicalHid = @"HID\VID_045E&PID_02FF&IG_00\a&1ac21d09&1&0000";
    private const string PhysicalUsb = @"USB\VID_20D6&PID_2028\0000013000000000";
    private const string VirtualDevice = @"HID\VID_045E&PID_028E&IG_00\1&2345&0&0000";
    private const string UcrPath = @"C:\Tools\UCR\UCR.exe";
    private const string XOutputPath = @"C:\Tools\XOutput\XOutput.exe";
    private const string BridgeExePath = @"C:\Apps\WindowsControllerBridge\WindowsControllerBridge.exe";

    [Fact]
    public async Task HidHide_PreservesExistingUcrAndXOutputWhitelistEntries()
    {
        var runner = new FakeProcessRunner();
        runner.AppWhitelist.Add(UcrPath);
        runner.AppWhitelist.Add(XOutputPath);

        var service = new HidHideCliService(runner, _ => true, @"C:\Fake\HidHideCLI.exe");

        await service.RegisterApplicationAsync(BridgeExePath);

        Assert.Contains(UcrPath, runner.AppWhitelist);
        Assert.Contains(XOutputPath, runner.AppWhitelist);
        Assert.Contains(BridgeExePath, runner.AppWhitelist);
        Assert.DoesNotContain(runner.Commands, c => c.Contains("--app-unreg", StringComparison.OrdinalIgnoreCase));
        Assert.DoesNotContain(runner.Commands, c => c.Contains("--app-clean", StringComparison.OrdinalIgnoreCase));
    }

    [Fact]
    public async Task HidHide_RefusesToHideVirtualXbox360Device()
    {
        var runner = new FakeProcessRunner();
        var service = new HidHideCliService(runner, _ => true, @"C:\Fake\HidHideCLI.exe");

        await Assert.ThrowsAsync<InvalidOperationException>(() =>
            service.HideDevicesAsync([VirtualDevice]));

        Assert.Empty(runner.HiddenDevices);
    }

    [Fact]
    public async Task HidHide_UnhideSessionDevices_LeavesPreexistingHiddenDevicesIntact()
    {
        var preexisting = @"HID\VID_1234&PID_5678\0&0000";
        var runner = new FakeProcessRunner();
        runner.HiddenDevices.Add(preexisting);

        var service = new HidHideCliService(runner, _ => true, @"C:\Fake\HidHideCLI.exe");
        await service.HideDevicesAsync([PhysicalHid, PhysicalUsb]);

        Assert.Contains(preexisting, runner.HiddenDevices);
        Assert.Contains(PhysicalHid, runner.HiddenDevices);
        Assert.Contains(PhysicalUsb, runner.HiddenDevices);

        await service.UnhideSessionDevicesAsync();

        Assert.Contains(preexisting, runner.HiddenDevices);
        Assert.DoesNotContain(PhysicalHid, runner.HiddenDevices);
        Assert.DoesNotContain(PhysicalUsb, runner.HiddenDevices);
    }

    [Fact]
    public async Task Bridge_RollsBackHidHide_WhenInputStopsAfterCloaking()
    {
        var input = new FakeControllerInput();
        var backend = new FakeVirtualBackend();
        var discovery = new FakeDiscoveryService(virtualPresent: true);
        var runner = new FakeProcessRunner();
        runner.AppWhitelist.Add(UcrPath);
        var hidHide = new HidHideCliService(runner, _ => true, @"C:\Fake\HidHideCLI.exe");

        // Simulate controller becoming unreadable right when HidHide cloaking turns on.
        runner.OnCloakOn = () => input.IsConnected = false;

        using var bridge = new ControllerBridgeService(input, backend, discovery, hidHide, BridgeExePath);
        var device = new PhysicalControllerDevice(
            PhysicalHid, PhysicalUsb, "Xbox Controller", "045E", "02FF", 0, true, false, true);

        await Assert.ThrowsAsync<InvalidOperationException>(() =>
            bridge.StartAsync(device, 0, hidePhysicalController: true, DeadzoneSettings.CreateDefault(), 250));

        // Must have rolled back cleanly: cloak OFF, session devices unhidden, virtual disconnected, UCR preserved.
        Assert.False(runner.CloakEnabled);
        Assert.Empty(hidHide.SessionHiddenDevices);
        Assert.DoesNotContain(PhysicalHid, runner.HiddenDevices);
        Assert.DoesNotContain(PhysicalUsb, runner.HiddenDevices);
        Assert.False(backend.IsControllerCreated);
        Assert.Contains(UcrPath, runner.AppWhitelist);
    }

    [Fact]
    public async Task Bridge_HandlesDisconnectAndReconnect_SendingNeutralStateWhileDisconnected()
    {
        var input = new FakeControllerInput
        {
            IsConnected = true,
            CurrentState = new ControllerState(
                IsConnected: true,
                PacketNumber: 1,
                Buttons: ControllerButtons.A | ControllerButtons.RightShoulder,
                LeftTrigger: 200,
                RightTrigger: 100,
                LeftThumbX: 25000,
                LeftThumbY: -10000,
                RightThumbX: 0,
                RightThumbY: 0),
        };
        var backend = new FakeVirtualBackend();
        var discovery = new FakeDiscoveryService(virtualPresent: true);
        var runner = new FakeProcessRunner();
        var hidHide = new HidHideCliService(runner, _ => true, @"C:\Fake\HidHideCLI.exe");

        using var bridge = new ControllerBridgeService(input, backend, discovery, hidHide, BridgeExePath);
        var device = new PhysicalControllerDevice(
            PhysicalHid, PhysicalUsb, "Xbox Controller", "045E", "02FF", 0, true, false, true);

        await bridge.StartAsync(device, 0, hidePhysicalController: false, DeadzoneSettings.CreateDefault(), 250);
        await Task.Delay(120);

        Assert.True(backend.LastSubmittedState.HasButton(ControllerButtons.A));
        Assert.True(backend.LastSubmittedState.HasButton(ControllerButtons.RightShoulder));
        Assert.Equal(200, backend.LastSubmittedState.LeftTrigger);

        // Simulate disconnect
        input.IsConnected = false;
        await Task.Delay(120);
        Assert.True(backend.NeutralCount > 0, "Expected neutral state to be sent when physical controller disconnected.");

        // Simulate reconnect with new button state
        input.CurrentState = new ControllerState(
            IsConnected: true,
            PacketNumber: 2,
            Buttons: ControllerButtons.Y,
            LeftTrigger: 0,
            RightTrigger: 255,
            LeftThumbX: 0,
            LeftThumbY: 32767,
            RightThumbX: 0,
            RightThumbY: 0);
        input.IsConnected = true;
        await Task.Delay(120);

        Assert.True(backend.LastSubmittedState.HasButton(ControllerButtons.Y));
        Assert.Equal(255, backend.LastSubmittedState.RightTrigger);
        Assert.Equal(32767, backend.LastSubmittedState.LeftThumbY);

        await bridge.StopAsync();
        Assert.False(backend.IsControllerCreated);
    }

    private sealed class FakeControllerInput : IPhysicalControllerInput
    {
        public volatile bool IsConnected = true;
        public ControllerState CurrentState = new(true, 1, ControllerButtons.None, 0, 0, 0, 0, 0, 0);

        public IReadOnlyList<int> GetConnectedSlots() => IsConnected ? [0] : [];

        public bool TryGetState(int userIndex, out ControllerState state)
        {
            if (userIndex == 0 && IsConnected)
            {
                state = CurrentState;
                return true;
            }

            state = ControllerState.Neutral;
            return false;
        }
    }

    private sealed class FakeVirtualBackend : IVirtualControllerBackend
    {
        public string BackendName => "Fake";
        public bool IsBusConnected { get; private set; }
        public bool IsControllerCreated { get; private set; }
        public int? VirtualXInputSlot => IsControllerCreated ? 1 : null;
        public ControllerState LastSubmittedState { get; private set; } = ControllerState.Neutral;
        public int NeutralCount { get; private set; }

        public void Connect() => IsBusConnected = true;
        public void CreateXbox360Controller() => IsControllerCreated = true;

        public void SubmitState(ControllerState state)
        {
            LastSubmittedState = state;
        }

        public void SendNeutralState()
        {
            NeutralCount++;
            LastSubmittedState = ControllerState.Neutral;
        }

        public void DisconnectController()
        {
            IsControllerCreated = false;
            IsBusConnected = false;
        }

        public void Dispose() => DisconnectController();
    }

    private sealed class FakeDiscoveryService : IDeviceDiscoveryService
    {
        private readonly bool _virtualPresent;
        public FakeDiscoveryService(bool virtualPresent) => _virtualPresent = virtualPresent;
        public IReadOnlyList<PhysicalControllerDevice> EnumerateControllers() => [];
        public bool IsVirtualXbox360Present() => _virtualPresent;
        public string? ResolveUsbParentPath(string hidDeviceInstancePath) => null;
    }

    private sealed class FakeProcessRunner : IProcessRunner
    {
        public List<string> Commands { get; } = [];
        public HashSet<string> AppWhitelist { get; } = new(StringComparer.OrdinalIgnoreCase);
        public HashSet<string> HiddenDevices { get; } = new(StringComparer.OrdinalIgnoreCase);
        public bool CloakEnabled { get; private set; }
        public Action? OnCloakOn { get; set; }

        public Task<ProcessExecutionResult> RunAsync(string fileName, string arguments, CancellationToken cancellationToken = default, TimeSpan? timeout = null)
        {
            Commands.Add(arguments);

            if (arguments == "--cloak-state")
            {
                return Task.FromResult(new ProcessExecutionResult(0, CloakEnabled ? "--cloak-on" : "--cloak-off", ""));
            }

            if (arguments == "--inv-state")
            {
                return Task.FromResult(new ProcessExecutionResult(0, "--inv-off", ""));
            }

            if (arguments == "--cloak-on")
            {
                CloakEnabled = true;
                OnCloakOn?.Invoke();
                return Task.FromResult(new ProcessExecutionResult(0, "", ""));
            }

            if (arguments == "--cloak-off")
            {
                CloakEnabled = false;
                return Task.FromResult(new ProcessExecutionResult(0, "", ""));
            }

            if (arguments == "--app-list")
            {
                var output = string.Join(Environment.NewLine, AppWhitelist.Select(a => $"--app-reg \"{a}\""));
                return Task.FromResult(new ProcessExecutionResult(0, output, ""));
            }

            if (arguments.StartsWith("--app-reg \"", StringComparison.OrdinalIgnoreCase))
            {
                var path = arguments["--app-reg \"".Length..].TrimEnd('"');
                AppWhitelist.Add(path);
                return Task.FromResult(new ProcessExecutionResult(0, "", ""));
            }

            if (arguments == "--dev-list")
            {
                var output = string.Join(Environment.NewLine, HiddenDevices.Select(d => $"--dev-hide \"{d}\""));
                return Task.FromResult(new ProcessExecutionResult(0, output, ""));
            }

            if (arguments.StartsWith("--dev-hide \"", StringComparison.OrdinalIgnoreCase))
            {
                var path = arguments["--dev-hide \"".Length..].TrimEnd('"');
                HiddenDevices.Add(path);
                return Task.FromResult(new ProcessExecutionResult(0, "", ""));
            }

            if (arguments.StartsWith("--dev-unhide \"", StringComparison.OrdinalIgnoreCase))
            {
                var path = arguments["--dev-unhide \"".Length..].TrimEnd('"');
                HiddenDevices.Remove(path);
                return Task.FromResult(new ProcessExecutionResult(0, "", ""));
            }

            return Task.FromResult(new ProcessExecutionResult(0, "", ""));
        }
    }
}
