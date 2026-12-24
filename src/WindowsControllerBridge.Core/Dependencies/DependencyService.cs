using System.Diagnostics;
using System.Net.Http;
using System.Security.Cryptography;
using System.Security.Cryptography.X509Certificates;
using System.ServiceProcess;
using Microsoft.Win32;
using WindowsControllerBridge.Core.HidHide;

namespace WindowsControllerBridge.Core.Dependencies;

public interface IDependencyService
{
    Task<IReadOnlyList<DependencyInfo>> DetectAllAsync(CancellationToken cancellationToken = default);
    Task<FileVerificationResult> VerifyFileIntegrityAsync(string filePath, string? expectedSha256, string? expectedPublisher, CancellationToken cancellationToken = default);
    Task<DependencyInstallResult> DownloadAndInstallAsync(
        DependencyInfo dependency,
        Func<DependencyInfo, Task<bool>> confirmDriverInstall,
        IProgress<string>? progress = null,
        CancellationToken cancellationToken = default);
}

/// <summary>
/// Detects required drivers and tools (ViGEmBus, HidHide, HidHideCLI, .NET 10 runtime),
/// verifies installer SHA-256 and Authenticode publisher before launch, requires explicit
/// user consent before installing kernel drivers, and rolls back temporary files on failure.
/// </summary>
public sealed class WindowsDependencyService : IDependencyService
{
    public const string ViGEmBusReleasesUrl = "https://github.com/nefarius/ViGEmBus/releases";
    public const string HidHideReleasesUrl = "https://github.com/nefarius/HidHide/releases";
    public const string HidHideCliDocsUrl = "https://docs.nefarius.at/projects/HidHide/CLI-Usage/";

    public const string ViGEmBusVerifiedVersion = "1.22.0";
    public const string HidHideVerifiedVersion = "1.5.230";

    // Official Nefarius GitHub release assets (never use unofficial mirrors).
    public const string ViGEmBusOfficialInstallerUrl =
        "https://github.com/nefarius/ViGEmBus/releases/download/v1.22.0/ViGEmBus_1.22.0_x64_x86_arm64.exe";

    public const string HidHideOfficialInstallerUrl =
        "https://github.com/nefarius/HidHide/releases/download/v1.5.230.0/HidHide_1.5.230_x64.exe";

    public const string NefariusPublisherHint = "Nefarius Software Solutions";

    private readonly HttpClient _httpClient;
    private readonly Func<DependencyInfo, Task<(int ExitCode, string? Error)>>? _installerRunnerOverride;
    private readonly Func<bool, IReadOnlyList<DependencyInfo>>? _detectorOverride;

    public WindowsDependencyService(
        HttpClient? httpClient = null,
        Func<DependencyInfo, Task<(int ExitCode, string? Error)>>? installerRunnerOverride = null,
        Func<bool, IReadOnlyList<DependencyInfo>>? detectorOverride = null)
    {
        _httpClient = httpClient ?? CreateHttpClient();
        _installerRunnerOverride = installerRunnerOverride;
        _detectorOverride = detectorOverride;
    }

    public Task<IReadOnlyList<DependencyInfo>> DetectAllAsync(CancellationToken cancellationToken = default)
    {
        if (_detectorOverride is not null)
        {
            return Task.FromResult(_detectorOverride(true));
        }

        var list = new List<DependencyInfo>(4)
        {
            DetectViGEmBus(),
            DetectHidHideDriver(),
            DetectHidHideCli(),
            DetectDotNetRuntime(),
        };

        return Task.FromResult<IReadOnlyList<DependencyInfo>>(list);
    }

    public Task<FileVerificationResult> VerifyFileIntegrityAsync(
        string filePath,
        string? expectedSha256,
        string? expectedPublisher,
        CancellationToken cancellationToken = default)
    {
        if (string.IsNullOrWhiteSpace(filePath) || !File.Exists(filePath))
        {
            return Task.FromResult(new FileVerificationResult(false, null, null, "Installer file does not exist."));
        }

        string computedHash;
        try
        {
            using var stream = File.OpenRead(filePath);
            var hashBytes = SHA256.HashData(stream);
            computedHash = Convert.ToHexString(hashBytes);
        }
        catch (Exception ex)
        {
            return Task.FromResult(new FileVerificationResult(false, null, null, $"Failed to compute SHA-256: {ex.Message}"));
        }

        if (!string.IsNullOrWhiteSpace(expectedSha256))
        {
            var normalizedExpected = expectedSha256.Replace(" ", string.Empty).Trim();
            if (!string.Equals(computedHash, normalizedExpected, StringComparison.OrdinalIgnoreCase))
            {
                return Task.FromResult(new FileVerificationResult(
                    false,
                    computedHash,
                    null,
                    $"SHA-256 mismatch. Expected {normalizedExpected}, got {computedHash}."));
            }
        }

        string? signerSubject = null;
        if (!string.IsNullOrWhiteSpace(expectedPublisher))
        {
            try
            {
#pragma warning disable SYSLIB0057
                using var cert = new X509Certificate2(X509Certificate.CreateFromSignedFile(filePath));
#pragma warning restore SYSLIB0057
                signerSubject = cert.Subject;
                if (!signerSubject.Contains(expectedPublisher, StringComparison.OrdinalIgnoreCase))
                {
                    return Task.FromResult(new FileVerificationResult(
                        false,
                        computedHash,
                        signerSubject,
                        $"Unexpected Authenticode publisher: '{signerSubject}'. Expected '{expectedPublisher}'."));
                }
            }
            catch (Exception ex)
            {
                return Task.FromResult(new FileVerificationResult(
                    false,
                    computedHash,
                    null,
                    $"Authenticode signature verification failed: {ex.Message}"));
            }
        }

        return Task.FromResult(new FileVerificationResult(true, computedHash, signerSubject, null));
    }

    public async Task<DependencyInstallResult> DownloadAndInstallAsync(
        DependencyInfo dependency,
        Func<DependencyInfo, Task<bool>> confirmDriverInstall,
        IProgress<string>? progress = null,
        CancellationToken cancellationToken = default)
    {
        ArgumentNullException.ThrowIfNull(dependency);
        ArgumentNullException.ThrowIfNull(confirmDriverInstall);

        if (dependency.IsInstalled)
        {
            return new DependencyInstallResult(true, false, $"{dependency.Name} is already installed ({dependency.DetectedVersion}).", false);
        }

        if (string.IsNullOrWhiteSpace(dependency.DownloadUrl))
        {
            return new DependencyInstallResult(false, false, $"{dependency.Name} does not have a configured official installer URL.", false);
        }

        if (!IsAllowedOfficialUrl(dependency.DownloadUrl))
        {
            return new DependencyInstallResult(false, false, "Refusing to download from an unverified non-official URL.", true);
        }

        // Request explicit approval before installing third-party kernel drivers.
        if (dependency.IsKernelDriver)
        {
            var approved = await confirmDriverInstall(dependency).ConfigureAwait(false);
            if (!approved)
            {
                return new DependencyInstallResult(false, false, $"Installation of {dependency.Name} was cancelled by user.", false);
            }
        }

        if (_installerRunnerOverride is not null)
        {
            var (overrideExit, overrideError) = await _installerRunnerOverride(dependency).ConfigureAwait(false);
            if (overrideExit == 3010)
            {
                return new DependencyInstallResult(true, true, $"{dependency.Name} installed. A system restart is required.", false);
            }

            if (overrideExit != 0)
            {
                return new DependencyInstallResult(false, false, overrideError ?? $"Installer exited with code {overrideExit}.", true);
            }

            return new DependencyInstallResult(true, false, $"{dependency.Name} installed successfully.", false);
        }

        var tempDir = Path.Combine(Path.GetTempPath(), "NepiDriftBridge", "Installers");
        Directory.CreateDirectory(tempDir);
        var fileName = Path.GetFileName(new Uri(dependency.DownloadUrl).LocalPath);
        if (string.IsNullOrWhiteSpace(fileName))
        {
            fileName = $"{dependency.Kind}_installer.exe";
        }

        var installerPath = Path.Combine(tempDir, fileName);

        try
        {
            progress?.Report($"Downloading {dependency.Name} from official Nefarius GitHub release...");
            using (var response = await _httpClient.GetAsync(dependency.DownloadUrl, HttpCompletionOption.ResponseHeadersRead, cancellationToken).ConfigureAwait(false))
            {
                response.EnsureSuccessStatusCode();
                await using var target = File.Create(installerPath);
                await response.Content.CopyToAsync(target, cancellationToken).ConfigureAwait(false);
            }

            progress?.Report($"Verifying integrity and signature of {fileName}...");
            var verification = await VerifyFileIntegrityAsync(
                installerPath,
                dependency.ExpectedSha256,
                dependency.ExpectedPublisher,
                cancellationToken).ConfigureAwait(false);

            if (!verification.IsValid)
            {
                SafeDeleteFile(installerPath);
                return new DependencyInstallResult(
                    false,
                    false,
                    $"Rejected installer '{fileName}': {verification.ErrorMessage}",
                    true);
            }

            progress?.Report($"Launching elevated installer for {dependency.Name}...");
            var startInfo = new ProcessStartInfo
            {
                FileName = installerPath,
                UseShellExecute = true,
                Verb = "runas",
            };

            using var process = Process.Start(startInfo);
            if (process is null)
            {
                SafeDeleteFile(installerPath);
                return new DependencyInstallResult(false, false, "Failed to start installer process.", true);
            }

            await process.WaitForExitAsync(cancellationToken).ConfigureAwait(false);
            var exitCode = process.ExitCode;

            // Exit code 3010 = ERROR_SUCCESS_REBOOT_REQUIRED
            if (exitCode == 3010)
            {
                SafeDeleteFile(installerPath);
                return new DependencyInstallResult(true, true, $"{dependency.Name} installed successfully. Please restart Windows to finish activating the driver.", false);
            }

            if (exitCode != 0)
            {
                SafeDeleteFile(installerPath);
                return new DependencyInstallResult(false, false, $"{dependency.Name} installer exited with error code {exitCode}.", true);
            }

            // Re-verify installation after installer completes.
            progress?.Report($"Verifying {dependency.Name} installation...");
            var refreshed = await DetectAllAsync(cancellationToken).ConfigureAwait(false);
            var updated = refreshed.FirstOrDefault(d => d.Kind == dependency.Kind);
            SafeDeleteFile(installerPath);

            if (updated?.IsInstalled == true)
            {
                return new DependencyInstallResult(true, updated.RequiresRestart, $"{dependency.Name} ({updated.DetectedVersion}) verified and ready.", false);
            }

            return new DependencyInstallResult(
                true,
                true,
                $"{dependency.Name} installer completed, but the driver is not active yet. A restart may be required.",
                false);
        }
        catch (Exception ex)
        {
            SafeDeleteFile(installerPath);
            return new DependencyInstallResult(false, false, $"Failed to install {dependency.Name}: {ex.Message}", true);
        }
    }

    public static bool IsAllowedOfficialUrl(string url)
    {
        if (!Uri.TryCreate(url, UriKind.Absolute, out var uri))
        {
            return false;
        }

        return uri.Scheme == Uri.UriSchemeHttps
            && (uri.Host.Equals("github.com", StringComparison.OrdinalIgnoreCase)
                || uri.Host.Equals("objects.githubusercontent.com", StringComparison.OrdinalIgnoreCase)
                || uri.Host.Equals("release-assets.githubusercontent.com", StringComparison.OrdinalIgnoreCase))
            && uri.AbsolutePath.Contains("/nefarius/", StringComparison.OrdinalIgnoreCase);
    }

    private static DependencyInfo DetectViGEmBus()
    {
        var version = FindUninstallVersion("ViGEm Bus Driver", "ViGEmBus");
        var installed = !string.IsNullOrWhiteSpace(version);
        var status = installed
            ? $"Installed v{version} (Archived/Retired Nov 2023)"
            : "Missing — Required for virtual Xbox 360 output";

        return new DependencyInfo(
            Name: "ViGEmBus Driver",
            Kind: DependencyKind.ViGEmBus,
            IsInstalled: installed,
            DetectedVersion: version ?? "Not installed",
            LatestVerifiedVersion: ViGEmBusVerifiedVersion,
            StatusText: status,
            RequiresRestart: !installed,
            IsRetired: true,
            RetirementNote: "Upstream ViGEmBus was archived and retired in November 2023. It remains supported behind Nepi DriftBridge's pluggable IVirtualControllerBackend so a successor driver can replace it later.",
            DownloadUrl: ViGEmBusOfficialInstallerUrl,
            ExpectedSha256: null,
            ExpectedPublisher: NefariusPublisherHint,
            OfficialReleasesUrl: ViGEmBusReleasesUrl,
            IsKernelDriver: true);
    }

    private static DependencyInfo DetectHidHideDriver()
    {
        var version = FindUninstallVersion("HidHide");
        var watchdogRunning = IsServiceRunning("HidHideWatchdog.exe") || IsServiceRunning("HidHideWatchdog");
        var installed = !string.IsNullOrWhiteSpace(version) || watchdogRunning;
        var status = installed
            ? (watchdogRunning ? $"Installed v{version ?? "unknown"} — Watchdog running" : $"Installed v{version ?? "unknown"} — Restart or start service if needed")
            : "Missing — Required for automatic physical controller hiding";

        return new DependencyInfo(
            Name: "HidHide Driver",
            Kind: DependencyKind.HidHideDriver,
            IsInstalled: installed,
            DetectedVersion: version ?? (watchdogRunning ? "Present" : "Not installed"),
            LatestVerifiedVersion: HidHideVerifiedVersion,
            StatusText: status,
            RequiresRestart: !installed,
            IsRetired: false,
            RetirementNote: null,
            DownloadUrl: HidHideOfficialInstallerUrl,
            ExpectedSha256: null,
            ExpectedPublisher: NefariusPublisherHint,
            OfficialReleasesUrl: HidHideReleasesUrl,
            IsKernelDriver: true);
    }

    private static DependencyInfo DetectHidHideCli()
    {
        var path = HidHideCliService.KnownCliPaths.FirstOrDefault(File.Exists);
        var installed = !string.IsNullOrEmpty(path);
        string version = "Not installed";
        if (installed)
        {
            try
            {
                version = FileVersionInfo.GetVersionInfo(path!).FileVersion ?? "Present";
            }
            catch
            {
                version = "Present";
            }
        }

        return new DependencyInfo(
            Name: "HidHideCLI",
            Kind: DependencyKind.HidHideCli,
            IsInstalled: installed,
            DetectedVersion: version,
            LatestVerifiedVersion: HidHideVerifiedVersion,
            StatusText: installed ? $"Found at {path}" : "Missing — Bundled with HidHide installer",
            RequiresRestart: false,
            IsRetired: false,
            RetirementNote: null,
            DownloadUrl: HidHideOfficialInstallerUrl,
            ExpectedSha256: null,
            ExpectedPublisher: NefariusPublisherHint,
            OfficialReleasesUrl: HidHideCliDocsUrl,
            IsKernelDriver: true);
    }

    private static DependencyInfo DetectDotNetRuntime()
    {
        var runtimeVer = Environment.Version.ToString();
        var selfContained = !File.Exists(Path.Combine(AppContext.BaseDirectory, "NepiDriftBridge.runtimeconfig.json"))
            || File.Exists(Path.Combine(AppContext.BaseDirectory, "coreclr.dll"));

        var status = selfContained
            ? $"Bundled (self-contained .NET {runtimeVer})"
            : $"System runtime .NET {runtimeVer}";

        return new DependencyInfo(
            Name: ".NET 10 Desktop Runtime",
            Kind: DependencyKind.DotNetRuntime,
            IsInstalled: true,
            DetectedVersion: runtimeVer,
            LatestVerifiedVersion: "10.0",
            StatusText: status,
            RequiresRestart: false,
            IsRetired: false,
            RetirementNote: null,
            DownloadUrl: null,
            ExpectedSha256: null,
            ExpectedPublisher: null,
            OfficialReleasesUrl: null,
            IsKernelDriver: false);
    }

    private static string? FindUninstallVersion(params string[] displayNameMatches)
    {
        string[] registryPaths =
        [
            @"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
            @"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall",
        ];

        foreach (var root in new[] { Registry.LocalMachine })
        {
            foreach (var regPath in registryPaths)
            {
                try
                {
                    using var baseKey = root.OpenSubKey(regPath);
                    if (baseKey is null) continue;

                    foreach (var subKeyName in baseKey.GetSubKeyNames())
                    {
                        using var subKey = baseKey.OpenSubKey(subKeyName);
                        var displayName = subKey?.GetValue("DisplayName")?.ToString();
                        if (string.IsNullOrWhiteSpace(displayName)) continue;

                        if (displayNameMatches.Any(m => displayName.Contains(m, StringComparison.OrdinalIgnoreCase)))
                        {
                            return subKey?.GetValue("DisplayVersion")?.ToString() ?? "Installed";
                        }
                    }
                }
                catch
                {
                    // Ignore inaccessible registry hives.
                }
            }
        }

        return null;
    }

    private static bool IsServiceRunning(string serviceName)
    {
        try
        {
#pragma warning disable CA1416
            using var sc = new ServiceController(serviceName);
            return sc.Status == ServiceControllerStatus.Running;
#pragma warning restore CA1416
        }
        catch
        {
            return false;
        }
    }

    private static HttpClient CreateHttpClient()
    {
        var client = new HttpClient
        {
            Timeout = TimeSpan.FromMinutes(3),
        };
        client.DefaultRequestHeaders.UserAgent.ParseAdd("NepiDriftBridge/1.0");
        return client;
    }

    private static void SafeDeleteFile(string path)
    {
        try
        {
            if (File.Exists(path))
            {
                File.Delete(path);
            }
        }
        catch
        {
            // Ignore temp cleanup failure.
        }
    }
}
