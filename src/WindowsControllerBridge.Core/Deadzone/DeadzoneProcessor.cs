using WindowsControllerBridge.Core.Models;

namespace WindowsControllerBridge.Core.Deadzone;

/// <summary>
/// Pure math deadzone correction engine supporting radial (vector magnitude)
/// and independent per-axis modes, plus trigger deadzones and sensitivity scaling.
/// </summary>
public static class DeadzoneProcessor
{
    public static double NormalizeAxis(short value)
    {
        // Avoid asymmetric division overflow at -32768 while mapping endpoints cleanly to [-1.0, +1.0].
        return value < 0 ? value / 32768.0 : value / 32767.0;
    }

    public static short DenormalizeAxis(double normalized)
    {
        var clamped = Math.Clamp(normalized, -1.0, 1.0);
        if (clamped < 0.0)
        {
            return (short)Math.Clamp(Math.Round(clamped * 32768.0), short.MinValue, short.MaxValue);
        }

        return (short)Math.Clamp(Math.Round(clamped * 32767.0), short.MinValue, short.MaxValue);
    }

    public static (short X, short Y) ApplyStickDeadzone(
        short rawX,
        short rawY,
        double radialPercent,
        double independentXPercent,
        double independentYPercent,
        DeadzoneMode mode,
        double sensitivityPercent,
        bool antiDeadzoneEnabled,
        double antiDeadzonePercent = 0.0)
    {
        var sensitivity = Math.Clamp(sensitivityPercent, 10.0, 300.0) / 100.0;
        var antiDz = antiDeadzoneEnabled ? Math.Clamp(antiDeadzonePercent, 0.0, 30.0) / 100.0 : 0.0;

        if (mode == DeadzoneMode.Independent)
        {
            var nx = ApplySingleAxis(NormalizeAxis(rawX), independentXPercent, sensitivity, antiDz);
            var ny = ApplySingleAxis(NormalizeAxis(rawY), independentYPercent, sensitivity, antiDz);
            return (DenormalizeAxis(nx), DenormalizeAxis(ny));
        }

        var x = NormalizeAxis(rawX);
        var y = NormalizeAxis(rawY);
        var deadzone = Math.Clamp(radialPercent, 0.0, 30.0) / 100.0;
        var magnitude = Math.Sqrt((x * x) + (y * y));

        if (magnitude <= deadzone || magnitude == 0.0)
        {
            return (0, 0);
        }

        var dirX = x / magnitude;
        var dirY = y / magnitude;

        double rescaled;
        if (deadzone <= 0.0)
        {
            rescaled = Math.Min(magnitude, 1.0);
        }
        else
        {
            // Smoothly rescale (deadzone, 1.0] to (0.0, 1.0] preserving direction.
            rescaled = (Math.Min(magnitude, 1.0) - deadzone) / (1.0 - deadzone);
        }

        rescaled *= sensitivity;

        if (antiDz > 0.0 && rescaled > 0.0)
        {
            rescaled = antiDz + (rescaled * (1.0 - antiDz));
        }

        rescaled = Math.Clamp(rescaled, 0.0, 1.0);

        return (DenormalizeAxis(dirX * rescaled), DenormalizeAxis(dirY * rescaled));
    }

    public static byte ApplyTriggerDeadzone(
        byte rawValue,
        double deadzonePercent,
        double sensitivityPercent = 100.0)
    {
        var deadzone = Math.Clamp(deadzonePercent, 0.0, 30.0) / 100.0;
        var sensitivity = Math.Clamp(sensitivityPercent, 10.0, 300.0) / 100.0;
        var normalized = rawValue / 255.0;

        if (normalized <= deadzone)
        {
            return 0;
        }

        var rescaled = deadzone <= 0.0
            ? normalized
            : (normalized - deadzone) / (1.0 - deadzone);

        rescaled = Math.Clamp(rescaled * sensitivity, 0.0, 1.0);
        return (byte)Math.Clamp(Math.Round(rescaled * 255.0), 0, 255);
    }

    public static ControllerState Process(ControllerState input, DeadzoneSettings settings)
    {
        ArgumentNullException.ThrowIfNull(settings);

        if (!input.IsConnected)
        {
            return ControllerState.Neutral;
        }

        var (lx, ly) = ApplyStickDeadzone(
            input.LeftThumbX,
            input.LeftThumbY,
            settings.LeftStickDeadzonePercent,
            settings.LeftStickDeadzoneXPercent,
            settings.LeftStickDeadzoneYPercent,
            settings.Mode,
            settings.SensitivityPercent,
            settings.AntiDeadzoneEnabled,
            settings.AntiDeadzonePercent);

        var (rx, ry) = ApplyStickDeadzone(
            input.RightThumbX,
            input.RightThumbY,
            settings.RightStickDeadzonePercent,
            settings.RightStickDeadzoneXPercent,
            settings.RightStickDeadzoneYPercent,
            settings.Mode,
            settings.SensitivityPercent,
            settings.AntiDeadzoneEnabled,
            settings.AntiDeadzonePercent);

        var lt = ApplyTriggerDeadzone(input.LeftTrigger, settings.LeftTriggerDeadzonePercent, settings.SensitivityPercent);
        var rt = ApplyTriggerDeadzone(input.RightTrigger, settings.RightTriggerDeadzonePercent, settings.SensitivityPercent);

        return new ControllerState(
            IsConnected: true,
            PacketNumber: input.PacketNumber,
            Buttons: input.Buttons,
            LeftTrigger: lt,
            RightTrigger: rt,
            LeftThumbX: lx,
            LeftThumbY: ly,
            RightThumbX: rx,
            RightThumbY: ry);
    }

    private static double ApplySingleAxis(double value, double deadzonePercent, double sensitivity, double antiDz)
    {
        var deadzone = Math.Clamp(deadzonePercent, 0.0, 30.0) / 100.0;
        var abs = Math.Abs(value);

        if (abs <= deadzone)
        {
            return 0.0;
        }

        var rescaled = deadzone <= 0.0
            ? Math.Min(abs, 1.0)
            : (Math.Min(abs, 1.0) - deadzone) / (1.0 - deadzone);

        rescaled *= sensitivity;

        if (antiDz > 0.0 && rescaled > 0.0)
        {
            rescaled = antiDz + (rescaled * (1.0 - antiDz));
        }

        rescaled = Math.Clamp(rescaled, 0.0, 1.0);
        return Math.CopySign(rescaled, value);
    }
}
