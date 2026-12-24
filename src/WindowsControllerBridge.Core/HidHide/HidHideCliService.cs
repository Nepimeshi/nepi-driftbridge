using System.Text.RegularExpressions;
using WindowsControllerBridge.Core.Devices;
using WindowsControllerBridge.Core.Models;

namespace WindowsControllerBridge.Core.HidHide;

/// <summary>
/// Safe, serialized wrapper around HidHideCLI.exe.
/// - Serializes all CLI invocations via SemaphoreSlim so parallel processes never collide on HidHide's exclusive control device.
/// - Detects open HidHideClient (Configuration Client) conflicts with clear diagnostics.
/// - Terminates stale HidHideCLI processes safely while NEVER touching HidHideWatchdog.
/// - Enforces bounded timeouts on every CLI call.
/// - Preserves existing UCR / XOutput whitelist entries and hidden device rules.
/// - Strictly refuses to hide the virtual Xbox 360 device (VID_045E&amp;PID_028E).
/// </summary>
public sealed partial class HidHideCliService : IHidHideService
{
    public static readonly string[] KnownCliPaths =
    [
        @"C:\Program Files\Nefarius Software Solutions\HidHide\x64\HidHideCLI.exe",
        @"C:\Program Files\Nefarius Software Solutions\HidHide\HidHideCLI.exe",
        @"C:\Program Files (x86)\Nefarius Software Solutions\HidHide\HidHideCLI.exe",
    ];

    private static readonly TimeSpan CliTimeout = TimeSpan.FromSeconds(8);

    private readonly IProcessRunner _processRunner;
    private readonly IHidHideProcessInspector _processInspector;
    private readonly Func<string, bool> _fileExists;
    private readonly SemaphoreSlim _cliLock = new(1, 1);
    private readonly object _sync = new();
    private readonly HashSet<string> _sessionHiddenDevices = new(StringComparer.OrdinalIgnoreCase);

    public string? CliPath { get; }
    public bool IsAvailable => !string.IsNullOrEmpty(CliPath);

    public IReadOnlyCollection<string> SessionHiddenDevices
    {
        get
        {
            lock (_sync)
            {
                return _sessionHiddenDevices.ToArray();
            }
        }
    }

    public HidHideCliService(
        IProcessRunner? processRunner = null,
        Func<string, bool>? fileExists = null,
        string? explicitCliPath = null,
        IHidHideProcessInspector? processInspector = null)
    {
        _processRunner = processRunner ?? new SystemProcessRunner();
        _processInspector = processInspector ?? new SystemHidHideProcessInspector();
        _fileExists = fileExists ?? File.Exists;
        CliPath = !string.IsNullOrWhiteSpace(explicitCliPath) && _fileExists(explicitCliPath)
            ? explicitCliPath
            : KnownCliPaths.FirstOrDefault(_fileExists);
    }

    public async Task<HidHideStatusSnapshot> GetStatusAsync(string currentExecutablePath, CancellationToken cancellationToken = default)
    {
        if (!IsAvailable)
        {
            return new HidHideStatusSnapshot(
                IsAvailable: false,
                CliPath: null,
                IsCloakingEnabled: false,
                IsInverseEnabled: false,
                WhitelistedApplications: [],
                HiddenDevices: [],
                IsCurrentAppWhitelisted: false,
                ErrorMessage: "HidHideCLI.exe not found in known installation locations.");
        }

        if (_processInspector.IsConfigurationClientRunning())
        {
            return new HidHideStatusSnapshot(
                IsAvailable: true,
                CliPath: CliPath,
                IsCloakingEnabled: false,
                IsInverseEnabled: false,
                WhitelistedApplications: [],
                HiddenDevices: [],
                IsCurrentAppWhitelisted: false,
                ErrorMessage: "HidHide Configuration Client is currently open. Close HidHideClient so Nepi DriftBridge can access the HidHide control device exclusively.");
        }

        await _cliLock.WaitAsync(cancellationToken).ConfigureAwait(false);
        try
        {
            _processInspector.TerminateStaleCliProcesses();

            var cloakResult = await ExecuteUnlockedAsync("--cloak-state", cancellationToken).ConfigureAwait(false);
            var invResult = await ExecuteUnlockedAsync("--inv-state", cancellationToken).ConfigureAwait(false);
            var appListResult = await ExecuteUnlockedAsync("--app-list", cancellationToken).ConfigureAwait(false);
            var devListResult = await ExecuteUnlockedAsync("--dev-list", cancellationToken).ConfigureAwait(false);

            var combinedError = FirstNonEmptyError(cloakResult, invResult, appListResult, devListResult);
            var apps = ParseQuotedOrLineEntries(appListResult.StandardOutput, "--app-reg");
            var devs = ParseQuotedOrLineEntries(devListResult.StandardOutput, "--dev-hide");

            var isCloakOn = ParseOnState(cloakResult.StandardOutput);
            var isInvOn = ParseOnState(invResult.StandardOutput);
            var isWhitelisted = apps.Any(a => string.Equals(a, currentExecutablePath, StringComparison.OrdinalIgnoreCase));

            return new HidHideStatusSnapshot(
                IsAvailable: true,
                CliPath: CliPath,
                IsCloakingEnabled: isCloakOn,
                IsInverseEnabled: isInvOn,
                WhitelistedApplications: apps,
                HiddenDevices: devs,
                IsCurrentAppWhitelisted: isWhitelisted,
                ErrorMessage: combinedError);
        }
        catch (Exception ex)
        {
            return new HidHideStatusSnapshot(
                IsAvailable: true,
                CliPath: CliPath,
                IsCloakingEnabled: false,
                IsInverseEnabled: false,
                WhitelistedApplications: [],
                HiddenDevices: [],
                IsCurrentAppWhitelisted: false,
                ErrorMessage: ex.Message);
        }
        finally
        {
            _cliLock.Release();
        }
    }

    public async Task<bool> GetCloakStateAsync(CancellationToken cancellationToken = default)
    {
        EnsureAvailable();
        await _cliLock.WaitAsync(cancellationToken).ConfigureAwait(false);
        try
        {
            PrepareExclusiveAccess();
            var result = await ExecuteUnlockedAsync("--cloak-state", cancellationToken).ConfigureAwait(false);
            EnsureSucceeded(result, "read HidHide cloaking state");
            return ParseOnState(result.StandardOutput);
        }
        finally
        {
            _cliLock.Release();
        }
    }

    public async Task<bool> IsApplicationWhitelistedAsync(string executablePath, CancellationToken cancellationToken = default)
    {
        EnsureAvailable();
        await _cliLock.WaitAsync(cancellationToken).ConfigureAwait(false);
        try
        {
            PrepareExclusiveAccess();
            var result = await ExecuteUnlockedAsync("--app-list", cancellationToken).ConfigureAwait(false);
            EnsureSucceeded(result, "read HidHide application whitelist");
            var apps = ParseQuotedOrLineEntries(result.StandardOutput, "--app-reg");
            return apps.Any(a => string.Equals(a, executablePath, StringComparison.OrdinalIgnoreCase));
        }
        finally
        {
            _cliLock.Release();
        }
    }

    public async Task RegisterApplicationAsync(string executablePath, CancellationToken cancellationToken = default)
    {
        EnsureAvailable();
        if (string.IsNullOrWhiteSpace(executablePath))
        {
            throw new ArgumentException("Executable path cannot be empty.", nameof(executablePath));
        }

        await _cliLock.WaitAsync(cancellationToken).ConfigureAwait(false);
        try
        {
            PrepareExclusiveAccess();

            // Check existing whitelist first so we never overwrite or disturb UCR / XOutput entries.
            var existingResult = await ExecuteUnlockedAsync("--app-list", cancellationToken).ConfigureAwait(false);
            EnsureSucceeded(existingResult, "read HidHide application whitelist");

            var existingApps = ParseQuotedOrLineEntries(existingResult.StandardOutput, "--app-reg");
            if (existingApps.Any(a => string.Equals(a, executablePath, StringComparison.OrdinalIgnoreCase)))
            {
                return;
            }

            var regResult = await ExecuteUnlockedAsync($"--app-reg \"{executablePath}\"", cancellationToken).ConfigureAwait(false);
            EnsureSucceeded(regResult, "register application in HidHide whitelist");
        }
        finally
        {
            _cliLock.Release();
        }
    }

    public async Task HideDevicesAsync(IEnumerable<string> deviceInstancePaths, CancellationToken cancellationToken = default)
    {
        EnsureAvailable();

        await _cliLock.WaitAsync(cancellationToken).ConfigureAwait(false);
        try
        {
            PrepareExclusiveAccess();

            var existingResult = await ExecuteUnlockedAsync("--dev-list", cancellationToken).ConfigureAwait(false);
            EnsureSucceeded(existingResult, "read HidHide hidden device list");
            var existingDevices = new HashSet<string>(
                ParseQuotedOrLineEntries(existingResult.StandardOutput, "--dev-hide"),
                StringComparer.OrdinalIgnoreCase);

            foreach (var rawPath in deviceInstancePaths)
            {
                if (string.IsNullOrWhiteSpace(rawPath) || rawPath.StartsWith("XINPUT\\", StringComparison.OrdinalIgnoreCase))
                {
                    continue;
                }

                if (WindowsDeviceDiscoveryService.IsVirtualDeviceId(rawPath))
                {
                    throw new InvalidOperationException(
                        $"Refusing to hide virtual Xbox 360 device ({rawPath}).");
                }

                if (existingDevices.Contains(rawPath))
                {
                    // Already hidden by existing user configuration (e.g. UCR/XOutput); leave ownership intact.
                    continue;
                }

                var hideResult = await ExecuteUnlockedAsync($"--dev-hide \"{rawPath}\"", cancellationToken).ConfigureAwait(false);
                EnsureSucceeded(hideResult, $"hide device {rawPath}");

                lock (_sync)
                {
                    _sessionHiddenDevices.Add(rawPath);
                }

                existingDevices.Add(rawPath);
            }
        }
        finally
        {
            _cliLock.Release();
        }
    }

    public async Task UnhideSessionDevicesAsync(CancellationToken cancellationToken = default)
    {
        if (!IsAvailable)
        {
            return;
        }

        await _cliLock.WaitAsync(cancellationToken).ConfigureAwait(false);
        try
        {
            _processInspector.TerminateStaleCliProcesses();

            string[] toUnhide;
            lock (_sync)
            {
                toUnhide = _sessionHiddenDevices.ToArray();
            }

            foreach (var path in toUnhide)
            {
                try
                {
                    await ExecuteUnlockedAsync($"--dev-unhide \"{path}\"", cancellationToken).ConfigureAwait(false);
                }
                catch
                {
                    // Continue unhiding remaining paths during rollback/shutdown.
                }
                finally
                {
                    lock (_sync)
                    {
                        _sessionHiddenDevices.Remove(path);
                    }
                }
            }
        }
        finally
        {
            _cliLock.Release();
        }
    }

    public async Task SetCloakingEnabledAsync(bool enabled, CancellationToken cancellationToken = default)
    {
        EnsureAvailable();

        await _cliLock.WaitAsync(cancellationToken).ConfigureAwait(false);
        try
        {
            PrepareExclusiveAccess();
            var flag = enabled ? "--cloak-on" : "--cloak-off";
            var result = await ExecuteUnlockedAsync(flag, cancellationToken).ConfigureAwait(false);
            EnsureSucceeded(result, enabled ? "enable HidHide cloaking" : "disable HidHide cloaking");
        }
        finally
        {
            _cliLock.Release();
        }
    }

    public async Task EmergencyRecoverAsync(CancellationToken cancellationToken = default)
    {
        if (!IsAvailable)
        {
            throw new FileNotFoundException("HidHideCLI.exe was not found on this machine.");
        }

        await _cliLock.WaitAsync(cancellationToken).ConfigureAwait(false);
        try
        {
            _processInspector.TerminateStaleCliProcesses();

            // Always disable cloaking first so physical controllers are immediately visible again.
            await ExecuteUnlockedAsync("--cloak-off", cancellationToken).ConfigureAwait(false);

            string[] toUnhide;
            lock (_sync)
            {
                toUnhide = _sessionHiddenDevices.ToArray();
            }

            foreach (var path in toUnhide)
            {
                try
                {
                    await ExecuteUnlockedAsync($"--dev-unhide \"{path}\"", cancellationToken).ConfigureAwait(false);
                }
                catch
                {
                    // Best-effort cleanup.
                }
                finally
                {
                    lock (_sync)
                    {
                        _sessionHiddenDevices.Remove(path);
                    }
                }
            }
        }
        finally
        {
            _cliLock.Release();
        }
    }

    public static bool ParseOnState(string output)
    {
        if (string.IsNullOrWhiteSpace(output))
        {
            return false;
        }

        if (output.Contains("--cloak-on", StringComparison.OrdinalIgnoreCase)
            || output.Contains("--inv-on", StringComparison.OrdinalIgnoreCase))
        {
            return true;
        }

        if (output.Contains("--cloak-off", StringComparison.OrdinalIgnoreCase)
            || output.Contains("--inv-off", StringComparison.OrdinalIgnoreCase))
        {
            return false;
        }

        if (output.Contains("inactive", StringComparison.OrdinalIgnoreCase)
            || output.Contains("disabled", StringComparison.OrdinalIgnoreCase)
            || output.Contains("off", StringComparison.OrdinalIgnoreCase))
        {
            return false;
        }

        return output.Contains("active", StringComparison.OrdinalIgnoreCase)
            || output.Contains("enabled", StringComparison.OrdinalIgnoreCase)
            || output.Contains("on", StringComparison.OrdinalIgnoreCase)
            || output.Contains("true", StringComparison.OrdinalIgnoreCase);
    }

    public static IReadOnlyList<string> ParseQuotedOrLineEntries(string output, string expectedPrefix)
    {
        var entries = new List<string>();
        if (string.IsNullOrWhiteSpace(output))
        {
            return entries;
        }

        var matches = QuotedValueRegex().Matches(output);
        if (matches.Count > 0)
        {
            foreach (Match m in matches)
            {
                var value = m.Groups[1].Value.Trim();
                if (!string.IsNullOrEmpty(value))
                {
                    entries.Add(value);
                }
            }

            return entries;
        }

        foreach (var rawLine in output.Split(['\r', '\n'], StringSplitOptions.RemoveEmptyEntries))
        {
            var line = rawLine.Trim();
            if (line.StartsWith("Error code", StringComparison.OrdinalIgnoreCase))
            {
                continue;
            }

            if (line.StartsWith(expectedPrefix, StringComparison.OrdinalIgnoreCase))
            {
                line = line[expectedPrefix.Length..].Trim().Trim('"');
            }

            if (!string.IsNullOrEmpty(line))
            {
                entries.Add(line);
            }
        }

        return entries;
    }

    private void PrepareExclusiveAccess()
    {
        if (_processInspector.IsConfigurationClientRunning())
        {
            throw new InvalidOperationException(
                "HidHide Configuration Client (HidHideClient.exe) is currently open. " +
                "HidHide allows only one process to access its control device at a time. " +
                "Please close HidHide Configuration Client and try again.");
        }

        _processInspector.TerminateStaleCliProcesses();
    }

    private Task<ProcessExecutionResult> ExecuteUnlockedAsync(string arguments, CancellationToken cancellationToken)
    {
        return _processRunner.RunAsync(CliPath!, arguments, cancellationToken, CliTimeout);
    }

    private void EnsureAvailable()
    {
        if (!IsAvailable)
        {
            throw new FileNotFoundException("HidHideCLI.exe was not found on this machine.");
        }
    }

    private static void EnsureSucceeded(ProcessExecutionResult result, string action)
    {
        if (result.TimedOut)
        {
            throw new TimeoutException($"Timed out attempting to {action}. {result.StandardError}".Trim());
        }

        if (result.ExitCode != 0
            || result.StandardOutput.Contains("Error code", StringComparison.OrdinalIgnoreCase)
            || result.StandardError.Contains("Error code", StringComparison.OrdinalIgnoreCase))
        {
            var detail = FirstNonEmptyError(result) ?? $"Exit code {result.ExitCode}";
            if (detail.Contains("0x0005", StringComparison.OrdinalIgnoreCase)
                || detail.Contains("Access is denied", StringComparison.OrdinalIgnoreCase))
            {
                detail += " (HidHide allows exclusive control-device access to one process at a time. Close HidHide Configuration Client or run as Administrator.)";
            }

            throw new InvalidOperationException($"Failed to {action}: {detail}");
        }
    }

    private static string? FirstNonEmptyError(params ProcessExecutionResult[] results)
    {
        foreach (var r in results)
        {
            if (r.TimedOut || r.ExitCode != 0 || r.StandardOutput.Contains("Error code", StringComparison.OrdinalIgnoreCase))
            {
                var err = string.IsNullOrWhiteSpace(r.StandardError) ? r.StandardOutput : r.StandardError;
                if (!string.IsNullOrWhiteSpace(err))
                {
                    return err.Trim();
                }
            }
        }

        return null;
    }

    [GeneratedRegex("\"([^\"]+)\"")]
    private static partial Regex QuotedValueRegex();
}
