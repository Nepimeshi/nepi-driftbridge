using WindowsControllerBridge.Core.Deadzone;
using WindowsControllerBridge.Core.Models;
using Xunit;

namespace WindowsControllerBridge.Tests;

public sealed class DeadzoneProcessorTests
{
    [Fact]
    public void RadialDeadzone_AtZero_PreservesInput()
    {
        var (x, y) = DeadzoneProcessor.ApplyStickDeadzone(
            rawX: 12345,
            rawY: -20000,
            radialPercent: 0,
            independentXPercent: 0,
            independentYPercent: 0,
            mode: DeadzoneMode.Radial,
            sensitivityPercent: 100,
            antiDeadzoneEnabled: false);

        Assert.InRange(x, 12344, 12346);
        Assert.InRange(y, -20001, -19999);
    }

    [Fact]
    public void RadialDeadzone_InsideDeadzone_ReturnsZero()
    {
        // 10% deadzone = 0.10 magnitude; (0.06, 0.07) has magnitude ~0.0922 < 0.10
        short rawX = (short)(32767 * 0.06);
        short rawY = (short)(32767 * 0.07);

        var (x, y) = DeadzoneProcessor.ApplyStickDeadzone(
            rawX, rawY,
            radialPercent: 10,
            independentXPercent: 0,
            independentYPercent: 0,
            mode: DeadzoneMode.Radial,
            sensitivityPercent: 100,
            antiDeadzoneEnabled: false);

        Assert.Equal(0, x);
        Assert.Equal(0, y);
    }

    [Fact]
    public void RadialDeadzone_ExactlyOnBoundary_ReturnsZero()
    {
        // Exact 0.10 along +X normalized -> 0.10 * 32767 = 3276.7 -> use 3276 (<= 0.10)
        short rawX = 3276;

        var (x, y) = DeadzoneProcessor.ApplyStickDeadzone(
            rawX, 0,
            radialPercent: 10,
            independentXPercent: 0,
            independentYPercent: 0,
            mode: DeadzoneMode.Radial,
            sensitivityPercent: 100,
            antiDeadzoneEnabled: false);

        Assert.Equal(0, x);
        Assert.Equal(0, y);
    }

    [Fact]
    public void RadialDeadzone_JustOutsideBoundary_ProducesSmallSmoothOutput()
    {
        // 10% deadzone; input at ~11% should map smoothly to ~1.1% output, NOT jump to 11%.
        short rawX = (short)Math.Ceiling(32767 * 0.11);

        var (x, y) = DeadzoneProcessor.ApplyStickDeadzone(
            rawX, 0,
            radialPercent: 10,
            independentXPercent: 0,
            independentYPercent: 0,
            mode: DeadzoneMode.Radial,
            sensitivityPercent: 100,
            antiDeadzoneEnabled: false);

        Assert.Equal(0, y);
        Assert.True(x > 0, $"Expected positive output just outside deadzone, got {x}");
        Assert.InRange(x, 300, 450); // ~0.0111 * 32767 ≈ 364
    }

    [Theory]
    [InlineData(32767, 0, 32767, 0)]
    [InlineData(-32768, 0, -32768, 0)]
    [InlineData(0, 32767, 0, 32767)]
    [InlineData(0, -32768, 0, -32768)]
    public void RadialDeadzone_FullDeflection_PreservesFullOutputRange(short rawX, short rawY, short expectedX, short expectedY)
    {
        var (x, y) = DeadzoneProcessor.ApplyStickDeadzone(
            rawX, rawY,
            radialPercent: 15,
            independentXPercent: 0,
            independentYPercent: 0,
            mode: DeadzoneMode.Radial,
            sensitivityPercent: 100,
            antiDeadzoneEnabled: false);

        Assert.Equal(expectedX, x);
        Assert.Equal(expectedY, y);
    }

    [Fact]
    public void RadialDeadzone_DiagonalMovement_PreservesDirectionAndDiffersFromAxial()
    {
        // Diagonal at 45 deg with magnitude 0.50: each axis is ~0.3536
        short rawX = (short)Math.Round(32767 * 0.5 * Math.Cos(Math.PI / 4.0));
        short rawY = (short)Math.Round(32767 * 0.5 * Math.Sin(Math.PI / 4.0));

        var (x, y) = DeadzoneProcessor.ApplyStickDeadzone(
            rawX, rawY,
            radialPercent: 10,
            independentXPercent: 10,
            independentYPercent: 10,
            mode: DeadzoneMode.Radial,
            sensitivityPercent: 100,
            antiDeadzoneEnabled: false);

        // Direction angle should remain 45 degrees (x ≈ y)
        Assert.InRange(Math.Abs(x - y), 0, 2);

        // Magnitude after rescaling (0.5 - 0.1) / 0.9 = 0.44444...
        var outMag = Math.Sqrt(
            Math.Pow(DeadzoneProcessor.NormalizeAxis(x), 2) +
            Math.Pow(DeadzoneProcessor.NormalizeAxis(y), 2));
        Assert.InRange(outMag, 0.44, 0.45);
    }

    [Fact]
    public void RadialDeadzone_NegativeAndPositiveQuadrants_MirrorSymmetrically()
    {
        var (px, py) = DeadzoneProcessor.ApplyStickDeadzone(20000, 15000, 10, 0, 0, DeadzoneMode.Radial, 100, false);
        var (nx, ny) = DeadzoneProcessor.ApplyStickDeadzone(-20000, -15000, 10, 0, 0, DeadzoneMode.Radial, 100, false);

        Assert.InRange(px + nx, -3, 3);
        Assert.InRange(py + ny, -3, 3);
    }

    [Fact]
    public void RadialDeadzone_SmallDiagonalJustInsideDeadzone_ZeroedEvenIfNotAxisAligned()
    {
        // With 10% radial deadzone, (0.08, 0.08) has magnitude ~0.1131 > 0.10 -> MUST NOT be zeroed!
        short rawX = (short)(32767 * 0.08);
        short rawY = (short)(32767 * 0.08);

        var (rx, ry) = DeadzoneProcessor.ApplyStickDeadzone(
            rawX, rawY, 10, 10, 10, DeadzoneMode.Radial, 100, false);
        var (ix, iy) = DeadzoneProcessor.ApplyStickDeadzone(
            rawX, rawY, 10, 10, 10, DeadzoneMode.Independent, 100, false);

        Assert.True(rx > 0 && ry > 0, "Radial mode must preserve diagonal vector whose magnitude exceeds deadzone.");
        Assert.Equal(0, ix);
        Assert.Equal(0, iy);
    }

    [Fact]
    public void Process_PreservesAll14ButtonsAndSimultaneousPresses()
    {
        var allButtons =
            ControllerButtons.DPadUp | ControllerButtons.DPadDown |
            ControllerButtons.DPadLeft | ControllerButtons.DPadRight |
            ControllerButtons.Start | ControllerButtons.Back |
            ControllerButtons.LeftThumb | ControllerButtons.RightThumb |
            ControllerButtons.LeftShoulder | ControllerButtons.RightShoulder |
            ControllerButtons.A | ControllerButtons.B |
            ControllerButtons.X | ControllerButtons.Y;

        var input = new ControllerState(
            IsConnected: true,
            PacketNumber: 42,
            Buttons: allButtons,
            LeftTrigger: 0,
            RightTrigger: 0,
            LeftThumbX: 0,
            LeftThumbY: 0,
            RightThumbX: 0,
            RightThumbY: 0);

        var output = DeadzoneProcessor.Process(input, DeadzoneSettings.CreateDefault());

        Assert.Equal(allButtons, output.Buttons);
        foreach (ControllerButtons btn in Enum.GetValues<ControllerButtons>())
        {
            if (btn == ControllerButtons.None) continue;
            Assert.True(output.HasButton(btn), $"Expected button {btn} to be preserved.");
        }
    }

    [Fact]
    public void Process_IndependentTriggerValuesAndDeadzones()
    {
        var settings = new DeadzoneSettings
        {
            LeftTriggerDeadzonePercent = 10,
            RightTriggerDeadzonePercent = 0,
        };

        var input = new ControllerState(
            IsConnected: true,
            PacketNumber: 1,
            Buttons: ControllerButtons.None,
            LeftTrigger: 20,   // ~7.8% < 10% -> 0
            RightTrigger: 128, // 0% dz -> stays 128
            LeftThumbX: 0,
            LeftThumbY: 0,
            RightThumbX: 0,
            RightThumbY: 0);

        var output = DeadzoneProcessor.Process(input, settings);

        Assert.Equal(0, output.LeftTrigger);
        Assert.Equal(128, output.RightTrigger);
    }

    [Fact]
    public void DefaultSettings_MatchRequiredDefaults()
    {
        var defaults = DeadzoneSettings.CreateDefault();

        Assert.Equal(10.0, defaults.LeftStickDeadzonePercent);
        Assert.Equal(0.0, defaults.RightStickDeadzonePercent);
        Assert.Equal(0.0, defaults.LeftTriggerDeadzonePercent);
        Assert.Equal(0.0, defaults.RightTriggerDeadzonePercent);
        Assert.Equal(DeadzoneMode.Radial, defaults.Mode);
        Assert.False(defaults.AntiDeadzoneEnabled);
        Assert.Equal(100.0, defaults.SensitivityPercent);
    }
}
