using System.Diagnostics;

namespace WindowsControllerBridge.Core.HidHide;

public sealed record ProcessExecutionResult(int ExitCode, string StandardOutput, string StandardError, bool TimedOut = false);

public interface IProcessRunner
{
    Task<ProcessExecutionResult> RunAsync(
        string fileName,
        string arguments,
        CancellationToken cancellationToken = default,
        TimeSpan? timeout = null);
}

public sealed class SystemProcessRunner : IProcessRunner
{
    public static readonly TimeSpan DefaultTimeout = TimeSpan.FromSeconds(8);

    public async Task<ProcessExecutionResult> RunAsync(
        string fileName,
        string arguments,
        CancellationToken cancellationToken = default,
        TimeSpan? timeout = null)
    {
        var effectiveTimeout = timeout ?? DefaultTimeout;
        var startInfo = new ProcessStartInfo
        {
            FileName = fileName,
            Arguments = arguments,
            UseShellExecute = false,
            CreateNoWindow = true,
            RedirectStandardOutput = true,
            RedirectStandardError = true,
            RedirectStandardInput = true,
        };

        using var process = new Process { StartInfo = startInfo };
        process.Start();

        // Immediately close stdin so CLI tools like HidHideCLI never block waiting for console input.
        try
        {
            process.StandardInput.Close();
        }
        catch
        {
            // Ignore if stream was already closed.
        }

        var stdoutTask = process.StandardOutput.ReadToEndAsync();
        var stderrTask = process.StandardError.ReadToEndAsync();

        using var timeoutCts = CancellationTokenSource.CreateLinkedTokenSource(cancellationToken);
        timeoutCts.CancelAfter(effectiveTimeout);

        var timedOut = false;
        try
        {
            await process.WaitForExitAsync(timeoutCts.Token).ConfigureAwait(false);
        }
        catch (OperationCanceledException) when (!cancellationToken.IsCancellationRequested)
        {
            timedOut = true;
            TryKillProcessTree(process);
            await SafeWaitForExitAsync(process).ConfigureAwait(false);
        }
        catch (OperationCanceledException)
        {
            TryKillProcessTree(process);
            await SafeWaitForExitAsync(process).ConfigureAwait(false);
            throw;
        }

        var stdout = await SafeReadTaskAsync(stdoutTask).ConfigureAwait(false);
        var stderr = await SafeReadTaskAsync(stderrTask).ConfigureAwait(false);
        var exitCode = timedOut ? -1 : SafeGetExitCode(process);

        if (timedOut)
        {
            stderr = string.IsNullOrWhiteSpace(stderr)
                ? $"Process timed out after {effectiveTimeout.TotalSeconds:0.#}s and was terminated."
                : $"{stderr.Trim()}{Environment.NewLine}Process timed out after {effectiveTimeout.TotalSeconds:0.#}s and was terminated.";
        }

        return new ProcessExecutionResult(exitCode, stdout, stderr, timedOut);
    }

    private static void TryKillProcessTree(Process process)
    {
        try
        {
            if (!process.HasExited)
            {
                process.Kill(entireProcessTree: true);
            }
        }
        catch
        {
            // Best-effort cleanup.
        }
    }

    private static async Task SafeWaitForExitAsync(Process process)
    {
        try
        {
            using var waitCts = new CancellationTokenSource(TimeSpan.FromSeconds(2));
            await process.WaitForExitAsync(waitCts.Token).ConfigureAwait(false);
        }
        catch
        {
            // Best-effort wait.
        }
    }

    private static async Task<string> SafeReadTaskAsync(Task<string> task)
    {
        try
        {
            var completed = await Task.WhenAny(task, Task.Delay(500)).ConfigureAwait(false);
            return completed == task ? await task.ConfigureAwait(false) : string.Empty;
        }
        catch
        {
            return string.Empty;
        }
    }

    private static int SafeGetExitCode(Process process)
    {
        try
        {
            return process.HasExited ? process.ExitCode : -1;
        }
        catch
        {
            return -1;
        }
    }
}
