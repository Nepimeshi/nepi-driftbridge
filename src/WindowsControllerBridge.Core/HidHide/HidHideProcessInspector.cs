using System.Diagnostics;

namespace WindowsControllerBridge.Core.HidHide;

public sealed record HidHideProcessCleanupResult(int TerminatedCliCount, IReadOnlyList<string> Warnings);

public interface IHidHideProcessInspector
{
    bool IsConfigurationClientRunning();
    HidHideProcessCleanupResult TerminateStaleCliProcesses();
}

/// <summary>
/// Inspects running HidHide processes to prevent exclusive-access conflicts on the
/// HidHide control device. Explicitly never terminates HidHideWatchdog.
/// </summary>
public sealed class SystemHidHideProcessInspector : IHidHideProcessInspector
{
    public const string WatchdogProcessName = "HidHideWatchdog";
    public const string CliProcessName = "HidHideCLI";
    public const string ClientProcessName = "HidHideClient";

    public bool IsConfigurationClientRunning()
    {
        var processes = Process.GetProcessesByName(ClientProcessName);
        try
        {
            return processes.Length > 0;
        }
        finally
        {
            foreach (var p in processes)
            {
                p.Dispose();
            }
        }
    }

    public HidHideProcessCleanupResult TerminateStaleCliProcesses()
    {
        var warnings = new List<string>();
        var terminated = 0;

        Process[] cliProcesses;
        try
        {
            cliProcesses = Process.GetProcessesByName(CliProcessName);
        }
        catch (Exception ex)
        {
            return new HidHideProcessCleanupResult(0, [$"Failed to inspect HidHideCLI processes: {ex.Message}"]);
        }

        foreach (var proc in cliProcesses)
        {
            try
            {
                // Safety guard: explicitly never touch HidHideWatchdog.
                if (proc.ProcessName.Contains(WatchdogProcessName, StringComparison.OrdinalIgnoreCase))
                {
                    continue;
                }

                if (!string.Equals(proc.ProcessName, CliProcessName, StringComparison.OrdinalIgnoreCase))
                {
                    continue;
                }

                if (!proc.HasExited)
                {
                    proc.Kill(entireProcessTree: true);
                    proc.WaitForExit(2000);
                    terminated++;
                }
            }
            catch (Exception ex)
            {
                warnings.Add($"Could not terminate stale HidHideCLI (PID {SafePid(proc)}): {ex.Message}");
            }
            finally
            {
                proc.Dispose();
            }
        }

        return new HidHideProcessCleanupResult(terminated, warnings);
    }

    private static string SafePid(Process process)
    {
        try
        {
            return process.Id.ToString();
        }
        catch
        {
            return "?";
        }
    }
}
