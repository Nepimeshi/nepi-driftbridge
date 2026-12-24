using WindowsControllerBridge.Core.Models;

namespace WindowsControllerBridge.Core.HidHide;

public interface IHidHideService
{
    string? CliPath { get; }
    bool IsAvailable { get; }
    IReadOnlyCollection<string> SessionHiddenDevices { get; }

    Task<HidHideStatusSnapshot> GetStatusAsync(string currentExecutablePath, CancellationToken cancellationToken = default);
    Task<bool> GetCloakStateAsync(CancellationToken cancellationToken = default);
    Task<bool> IsApplicationWhitelistedAsync(string executablePath, CancellationToken cancellationToken = default);
    Task RegisterApplicationAsync(string executablePath, CancellationToken cancellationToken = default);
    Task HideDevicesAsync(IEnumerable<string> deviceInstancePaths, CancellationToken cancellationToken = default);
    Task UnhideSessionDevicesAsync(CancellationToken cancellationToken = default);
    Task SetCloakingEnabledAsync(bool enabled, CancellationToken cancellationToken = default);
    Task EmergencyRecoverAsync(CancellationToken cancellationToken = default);
}
