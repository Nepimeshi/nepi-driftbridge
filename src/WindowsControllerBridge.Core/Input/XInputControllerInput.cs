using System.Runtime.InteropServices;
using WindowsControllerBridge.Core.Models;

namespace WindowsControllerBridge.Core.Input;

/// <summary>
/// Reads physical Xbox controller input directly through XInputGetState.
/// Supports xinput1_4.dll with automatic fallback to xinput1_3.dll and xinput9_1_0.dll.
/// </summary>
public sealed class XInputControllerInput : IPhysicalControllerInput
{
    private const uint ErrorSuccess = 0;

    private readonly Func<uint, XInputStateNative, (uint Result, XInputStateNative State)> _getStateFunc;

    public XInputControllerInput()
    {
        _getStateFunc = SelectXInputImplementation();
    }

    public bool TryGetState(int userIndex, out ControllerState state)
    {
        if (userIndex is < 0 or > 3)
        {
            state = ControllerState.Neutral;
            return false;
        }

        var (result, nativeState) = _getStateFunc((uint)userIndex, default);
        if (result != ErrorSuccess)
        {
            state = ControllerState.Neutral;
            return false;
        }

        var gp = nativeState.Gamepad;
        state = new ControllerState(
            IsConnected: true,
            PacketNumber: nativeState.PacketNumber,
            Buttons: (ControllerButtons)gp.Buttons,
            LeftTrigger: gp.LeftTrigger,
            RightTrigger: gp.RightTrigger,
            LeftThumbX: gp.ThumbLX,
            LeftThumbY: gp.ThumbLY,
            RightThumbX: gp.ThumbRX,
            RightThumbY: gp.ThumbRY);
        return true;
    }

    public IReadOnlyList<int> GetConnectedSlots()
    {
        var connected = new List<int>(4);
        for (var i = 0; i < 4; i++)
        {
            if (TryGetState(i, out _))
            {
                connected.Add(i);
            }
        }

        return connected;
    }

    private static Func<uint, XInputStateNative, (uint, XInputStateNative)> SelectXInputImplementation()
    {
        if (TryProbe(() => XInputGetState_1_4(0, out _)))
        {
            return static (idx, _) =>
            {
                var r = XInputGetState_1_4(idx, out var s);
                return (r, s);
            };
        }

        if (TryProbe(() => XInputGetState_1_3(0, out _)))
        {
            return static (idx, _) =>
            {
                var r = XInputGetState_1_3(idx, out var s);
                return (r, s);
            };
        }

        return static (idx, _) =>
        {
            var r = XInputGetState_9_1_0(idx, out var s);
            return (r, s);
        };
    }

    private static bool TryProbe(Func<uint> probe)
    {
        try
        {
            _ = probe();
            return true;
        }
        catch (DllNotFoundException)
        {
            return false;
        }
        catch (EntryPointNotFoundException)
        {
            return false;
        }
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct XInputGamepadNative
    {
        public ushort Buttons;
        public byte LeftTrigger;
        public byte RightTrigger;
        public short ThumbLX;
        public short ThumbLY;
        public short ThumbRX;
        public short ThumbRY;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct XInputStateNative
    {
        public uint PacketNumber;
        public XInputGamepadNative Gamepad;
    }

    [DllImport("xinput1_4.dll", EntryPoint = "XInputGetState")]
    private static extern uint XInputGetState_1_4(uint dwUserIndex, out XInputStateNative pState);

    [DllImport("xinput1_3.dll", EntryPoint = "XInputGetState")]
    private static extern uint XInputGetState_1_3(uint dwUserIndex, out XInputStateNative pState);

    [DllImport("xinput9_1_0.dll", EntryPoint = "XInputGetState")]
    private static extern uint XInputGetState_9_1_0(uint dwUserIndex, out XInputStateNative pState);
}
