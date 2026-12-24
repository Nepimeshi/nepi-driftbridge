using System.Security.Cryptography;
using WindowsControllerBridge.Core.Bridge;
using WindowsControllerBridge.Core.Dependencies;
using WindowsControllerBridge.Core.Devices;
using WindowsControllerBridge.Core.HidHide;
using WindowsControllerBridge.Core.Input;
using WindowsControllerBridge.Core.Models;
using WindowsControllerBridge.Core.Settings;
using WindowsControllerBridge.Core.Virtual;
using Xunit;

namespace WindowsControllerBridge.Tests;

public sealed class NepiDriftBridgeEvolutionTests
{
    private const string PhysicalHid = @"HID\VID_045E&PID_02FF&IG_00\a&1ac21d09&1&0000";
    private const string PhysicalUsb = @"USB\VID_20D6&PID_2028\0000013000000000";
    private const string BridgeExePath = @"C:\Apps\NepiDriftBridge\NepiDriftBridge.exe";

    [Fact]
    public async Task StartAsync_AutomaticallyHidesPhysicalControllerAndRemainsActive()
    {
        var input = new StubInput();
        var backend = new StubVirtualBackend();
        var discovery = new StubDiscovery(virtualPresent: true);
        var runner = new SerializedFakeRunner { CloakEnabled = false };
        var inspector = new FakeProcessInspector();
        var hidHide = new HidHideCliService(runner, _ => true, @"C:\Fake\HidHideCLI.exe", inspector);

        using var bridge = new ControllerBridgeService(input, backend, discovery, hidHide, BridgeExePath);
        var device = new PhysicalControllerDevice(PhysicalHid, PhysicalUsb, "Xbox Controller", "045E", "02FF", 0, true, false, true);

        await bridge.StartAsync(device, 0, hidePhysicalController: true, DeadzoneSettings.CreateDefault(), 250);

        var snap = bridge.GetSnapshot();
        Assert.Equal(BridgeLifecycleState.Active, snap.LifecycleState);
        Assert.True(snap.HidHideEnabled);
        Assert.True(snap.PhysicalConnected);
        Assert.Contains(BridgeExePath, runner.AppWhitelist);
        Assert.Contains(PhysicalHid, runner.HiddenDevices);
        Assert.Contains(PhysicalUsb, runner.HiddenDevices);
        Assert.True(runner.CloakEnabled);
        Assert.Equal(PipelineStageState.Succeeded, snap.Pipeline.HidHideProtection);

        // Stop restores previous cloak state (OFF) and unhides session devices.
        await bridge.StopAsync();
        Assert.False(runner.CloakEnabled);
        Assert.Empty(runner.HiddenDevices);
        Assert.Equal(BridgeLifecycleState.Stopped, bridge.GetSnapshot().LifecycleState);
    }

    [Fact]
    public async Task StopAsync_RestoresPreviousCloakState_WhenCloakWasAlreadyOn()
    {
        var input = new StubInput();
        var backend = new StubVirtualBackend();
        var discovery = new StubDiscovery(virtualPresent: true);
        var runner = new SerializedFakeRunner { CloakEnabled = true };
        var preexistingDevice = @"HID\VID_9999&PID_0001\existing";
        runner.HiddenDevices.Add(preexistingDevice);

        var hidHide = new HidHideCliService(runner, _ => true, @"C:\Fake\HidHideCLI.exe", new FakeProcessInspector());
        using var bridge = new ControllerBridgeService(input, backend, discovery, hidHide, BridgeExePath);
        var device = new PhysicalControllerDevice(PhysicalHid, PhysicalUsb, "Xbox Controller", "045E", "02FF", 0, true, false, true);

        await bridge.StartAsync(device, 0, hidePhysicalController: true, DeadzoneSettings.CreateDefault(), 250);
        Assert.True(runner.CloakEnabled);

        await bridge.StopAsync();

        // Previous global cloak state was ON, so it must stay ON and keep unrelated device hidden.
        Assert.True(runner.CloakEnabled);
        Assert.Contains(preexistingDevice, runner.HiddenDevices);
        Assert.DoesNotContain(PhysicalHid, runner.HiddenDevices);
        Assert.DoesNotContain(PhysicalUsb, runner.HiddenDevices);
    }

    [Fact]
    public async Task HidHide_DetectsConfigurationClientConflict_AndExplainsClearly()
    {
        var runner = new SerializedFakeRunner();
        var inspector = new FakeProcessInspector { ClientRunning = true };
        var hidHide = new HidHideCliService(runner, _ => true, @"C:\Fake\HidHideCLI.exe", inspector);

        var ex = await Assert.ThrowsAsync<InvalidOperationException>(() =>
            hidHide.RegisterApplicationAsync(BridgeExePath));

        Assert.Contains("HidHideClient", ex.Message, StringComparison.OrdinalIgnoreCase);
        Assert.Empty(runner.Commands);
    }

    [Fact]
    public async Task HidHide_TerminatesStaleCliBeforeInvocation_AndSerializesConcurrentRequests()
    {
        var runner = new SerializedFakeRunner { ArtificialDelayMs = 40 };
        var inspector = new FakeProcessInspector();
        var hidHide = new HidHideCliService(runner, _ => true, @"C:\Fake\HidHideCLI.exe", inspector);

        var t1 = hidHide.GetCloakStateAsync();
        var t2 = hidHide.GetCloakStateAsync();
        var t3 = hidHide.GetCloakStateAsync();
        await Task.WhenAll(t1, t2, t3);

        Assert.Equal(1, runner.MaxConcurrencyObserved);
        Assert.True(inspector.TerminateCalls >= 3);
    }

    [Fact]
    public void SettingsStore_MigratesLegacySettingsWithoutDeletingBackup()
    {
        var tempRoot = Path.Combine(Path.GetTempPath(), $"NepiDriftBridgeTest_{Guid.NewGuid():N}");
        Directory.CreateDirectory(tempRoot);
        try
        {
            var legacyPath = Path.Combine(tempRoot, "WindowsControllerBridge", "settings.json");
            var newPath = Path.Combine(tempRoot, "NepiDriftBridge", "settings.json");
            Directory.CreateDirectory(Path.GetDirectoryName(legacyPath)!);

            var legacyStore = new JsonSettingsStore(legacyPath, Path.Combine(tempRoot, "unused.json"));
            var original = new AppSettings
            {
                PollingRateHz = 333,
                SelectedXInputSlot = 2,
                Deadzone = new DeadzoneSettings { LeftStickDeadzonePercent = 14.5 },
            };
            legacyStore.Save(original);

            var newStore = new JsonSettingsStore(newPath, legacyPath);
            var loaded = newStore.Load();

            Assert.True(newStore.MigratedFromLegacy);
            Assert.True(File.Exists(newPath));
            Assert.True(File.Exists(legacyPath)); // Backup preserved
            Assert.Equal(333, loaded.PollingRateHz);
            Assert.Equal(2, loaded.SelectedXInputSlot);
            Assert.Equal(14.5, loaded.Deadzone.LeftStickDeadzonePercent);
        }
        finally
        {
            Directory.Delete(tempRoot, recursive: true);
        }
    }

    [Fact]
    public async Task DependencyService_DetectsDependencies_AndVerifiesSha256()
    {
        var tempFile = Path.GetTempFileName();
        try
        {
            await File.WriteAllTextAsync(tempFile, "nepi-driftbridge-test-payload");
            var expectedHash = Convert.ToHexString(SHA256.HashData(await File.ReadAllBytesAsync(tempFile)));

            var service = new WindowsDependencyService();

            var valid = await service.VerifyFileIntegrityAsync(tempFile, expectedHash, null);
            Assert.True(valid.IsValid);

            var invalid = await service.VerifyFileIntegrityAsync(tempFile, "0000000000000000000000000000000000000000000000000000000000000000", null);
            Assert.False(invalid.IsValid);
            Assert.Contains("SHA-256 mismatch", invalid.ErrorMessage, StringComparison.OrdinalIgnoreCase);

            var detected = await service.DetectAllAsync();
            Assert.Contains(detected, d => d.Kind == DependencyKind.ViGEmBus && d.IsRetired);
            Assert.Contains(detected, d => d.Kind == DependencyKind.HidHideDriver);
            Assert.Contains(detected, d => d.Kind == DependencyKind.HidHideCli);
            Assert.Contains(detected, d => d.Kind == DependencyKind.DotNetRuntime && d.IsInstalled);
        }
        finally
        {
            File.Delete(tempFile);
        }
    }

    [Fact]
    public async Task DependencyService_RejectsUnofficialUrl_AndRollsBackFailedInstall()
    {
        var service = new WindowsDependencyService(
            installerRunnerOverride: _ => Task.FromResult<(int, string?)>((1603, "Installer failed.")));

        var badSource = new DependencyInfo(
            "Fake", DependencyKind.HidHideDriver, false, "None", "1.5.230",
            "Missing", true, false, null, "https://evil-mirror.example.com/setup.exe", null, "Nefarius", null, true);

        var badResult = await service.DownloadAndInstallAsync(badSource, _ => Task.FromResult(true));
        Assert.False(badResult.Success);
        Assert.True(badResult.RolledBack);

        var officialDep = new DependencyInfo(
            "HidHide Driver", DependencyKind.HidHideDriver, false, "None", "1.5.230",
            "Missing", true, false, null, WindowsDependencyService.HidHideOfficialInstallerUrl, null, "Nefarius", WindowsDependencyService.HidHideReleasesUrl, true);

        var failResult = await service.DownloadAndInstallAsync(officialDep, _ => Task.FromResult(true));
        Assert.False(failResult.Success);
        Assert.True(failResult.RolledBack);
    }

    private sealed class FakeProcessInspector : IHidHideProcessInspector
    {
        public bool ClientRunning { get; set; }
        public int TerminateCalls { get; private set; }
        public bool IsConfigurationClientRunning() => ClientRunning;

        public HidHideProcessCleanupResult TerminateStaleCliProcesses()
        {
            TerminateCalls++;
            return new HidHideProcessCleanupResult(0, []);
        }
    }

    private sealed class StubInput : IPhysicalControllerInput
    {
        public IReadOnlyList<int> GetConnectedSlots() => [0];
        public bool TryGetState(int userIndex, out ControllerState state)
        {
            if (userIndex == 0)
            {
                state = new ControllerState(true, 1, ControllerButtons.A, 0, 0, 5000, -5000, 0, 0);
                return true;
            }
            state = ControllerState.Neutral;
            return false;
        }
    }

    private sealed class StubVirtualBackend : IVirtualControllerBackend
    {
        public string BackendName => "Stub";
        public bool IsBusConnected { get; private set; }
        public bool IsControllerCreated { get; private set; }
        public int? VirtualXInputSlot => IsControllerCreated ? 1 : null;
        public void Connect() => IsBusConnected = true;
        public void CreateXbox360Controller() => IsControllerCreated = true;
        public void SubmitState(ControllerState state) { }
        public void SendNeutralState() { }
        public void DisconnectController() { IsControllerCreated = false; IsBusConnected = false; }
        public void Dispose() => DisconnectController();
    }

    private sealed class StubDiscovery(bool virtualPresent) : IDeviceDiscoveryService
    {
        public IReadOnlyList<PhysicalControllerDevice> EnumerateControllers() => [];
        public bool IsVirtualXbox360Present() => virtualPresent;
        public string? ResolveUsbParentPath(string hidDeviceInstancePath) => null;
    }

    private sealed class SerializedFakeRunner : IProcessRunner
    {
        private int _inFlight;
        public int MaxConcurrencyObserved { get; private set; }
        public int ArtificialDelayMs { get; set; }
        public List<string> Commands { get; } = [];
        public HashSet<string> AppWhitelist { get; } = new(StringComparer.OrdinalIgnoreCase);
        public HashSet<string> HiddenDevices { get; } = new(StringComparer.OrdinalIgnoreCase);
        public bool CloakEnabled { get; set; }

        public async Task<ProcessExecutionResult> RunAsync(string fileName, string arguments, CancellationToken cancellationToken = default, TimeSpan? timeout = null)
        {
            var current = Interlocked.Increment(ref _inFlight);
            if (current > MaxConcurrencyObserved) MaxConcurrencyObserved = current;

            try
            {
                if (ArtificialDelayMs > 0)
                {
                    await Task.Delay(ArtificialDelayMs, cancellationToken);
                }

                Commands.Add(arguments);
                if (arguments == "--cloak-state")
                    return new ProcessExecutionResult(0, CloakEnabled ? "--cloak-on" : "--cloak-off", "");
                if (arguments == "--inv-state")
                    return new ProcessExecutionResult(0, "--inv-off", "");
                if (arguments == "--cloak-on") { CloakEnabled = true; return new ProcessExecutionResult(0, "", ""); }
                if (arguments == "--cloak-off") { CloakEnabled = false; return new ProcessExecutionResult(0, "", ""); }
                if (arguments == "--app-list")
                    return new ProcessExecutionResult(0, string.Join(Environment.NewLine, AppWhitelist.Select(a => $"--app-reg \"{a}\"")), "");
                if (arguments.StartsWith("--app-reg \"", StringComparison.OrdinalIgnoreCase))
                {
                    AppWhitelist.Add(arguments["--app-reg \"".Length..].TrimEnd('"'));
                    return new ProcessExecutionResult(0, "", "");
                }
                if (arguments == "--dev-list")
                    return new ProcessExecutionResult(0, string.Join(Environment.NewLine, HiddenDevices.Select(d => $"--dev-hide \"{d}\"")), "");
                if (arguments.StartsWith("--dev-hide \"", StringComparison.OrdinalIgnoreCase))
                {
                    HiddenDevices.Add(arguments["--dev-hide \"".Length..].TrimEnd('"'));
                    return new ProcessExecutionResult(0, "", "");
                }
                if (arguments.StartsWith("--dev-unhide \"", StringComparison.OrdinalIgnoreCase))
                {
                    HiddenDevices.Remove(arguments["--dev-unhide \"".Length..].TrimEnd('"'));
                    return new ProcessExecutionResult(0, "", "");
                }

                return new ProcessExecutionResult(0, "", "");
            }
            finally
            {
                Interlocked.Decrement(ref _inFlight);
            }
        }
    }
}
