namespace WindowsControllerBridge.Core.Dependencies;

public enum DependencyKind
{
    ViGEmBus = 0,
    HidHideDriver = 1,
    HidHideCli = 2,
    DotNetRuntime = 3,
}

public sealed record DependencyInfo(
    string Name,
    DependencyKind Kind,
    bool IsInstalled,
    string DetectedVersion,
    string LatestVerifiedVersion,
    string StatusText,
    bool RequiresRestart,
    bool IsRetired,
    string? RetirementNote,
    string? DownloadUrl,
    string? ExpectedSha256,
    string? ExpectedPublisher,
    string? OfficialReleasesUrl,
    bool IsKernelDriver)
{
    public string InstalledBadge => IsInstalled ? "Installed" : "Missing";
    public bool CanInstall => !IsInstalled && !string.IsNullOrWhiteSpace(DownloadUrl);
}

public sealed record DependencyInstallResult(
    bool Success,
    bool RequiresRestart,
    string Message,
    bool RolledBack);

public sealed record FileVerificationResult(
    bool IsValid,
    string? ComputedSha256,
    string? SignerSubject,
    string? ErrorMessage);
