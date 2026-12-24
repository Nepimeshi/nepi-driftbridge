using Nefarius.ViGEm.Client;
using Nefarius.ViGEm.Client.Targets;
using Nefarius.ViGEm.Client.Targets.Xbox360;
using WindowsControllerBridge.Core.Models;

namespace WindowsControllerBridge.Core.Virtual;

/// <summary>
/// ViGEmBus 1.22.0 backend implementation for virtual Xbox 360 controller emulation.
/// AutoSubmitReport is disabled so all axes, triggers, and buttons arrive atomically in one report.
/// </summary>
public sealed class ViGEmVirtualControllerBackend : IVirtualControllerBackend
{
    private readonly object _sync = new();
    private ViGEmClient? _client;
    private IXbox360Controller? _controller;
    private int? _userIndex;
    private bool _disposed;

    public string BackendName => "ViGEmBus (Xbox 360)";

    public bool IsBusConnected
    {
        get
        {
            lock (_sync)
            {
                return _client is not null;
            }
        }
    }

    public bool IsControllerCreated
    {
        get
        {
            lock (_sync)
            {
                return _controller is not null;
            }
        }
    }

    public int? VirtualXInputSlot
    {
        get
        {
            lock (_sync)
            {
                return _userIndex;
            }
        }
    }

    public void Connect()
    {
        lock (_sync)
        {
            ObjectDisposedException.ThrowIf(_disposed, this);
            if (_client is not null)
            {
                return;
            }

            _client = new ViGEmClient();
        }
    }

    public void CreateXbox360Controller()
    {
        lock (_sync)
        {
            ObjectDisposedException.ThrowIf(_disposed, this);
            if (_client is null)
            {
                throw new InvalidOperationException("ViGEmBus client is not connected.");
            }

            if (_controller is not null)
            {
                return;
            }

            var controller = _client.CreateXbox360Controller();
            controller.AutoSubmitReport = false;
            controller.Connect();

            try
            {
                _userIndex = controller.UserIndex;
            }
            catch
            {
                _userIndex = null;
            }

            _controller = controller;
            SubmitNeutralLocked();
        }
    }

    public void SubmitState(ControllerState state)
    {
        lock (_sync)
        {
            if (_controller is null)
            {
                return;
            }

            var c = _controller;

            c.SetButtonState(Xbox360Button.Up, state.HasButton(ControllerButtons.DPadUp));
            c.SetButtonState(Xbox360Button.Down, state.HasButton(ControllerButtons.DPadDown));
            c.SetButtonState(Xbox360Button.Left, state.HasButton(ControllerButtons.DPadLeft));
            c.SetButtonState(Xbox360Button.Right, state.HasButton(ControllerButtons.DPadRight));

            c.SetButtonState(Xbox360Button.Start, state.HasButton(ControllerButtons.Start));
            c.SetButtonState(Xbox360Button.Back, state.HasButton(ControllerButtons.Back));
            c.SetButtonState(Xbox360Button.LeftThumb, state.HasButton(ControllerButtons.LeftThumb));
            c.SetButtonState(Xbox360Button.RightThumb, state.HasButton(ControllerButtons.RightThumb));
            c.SetButtonState(Xbox360Button.LeftShoulder, state.HasButton(ControllerButtons.LeftShoulder));
            c.SetButtonState(Xbox360Button.RightShoulder, state.HasButton(ControllerButtons.RightShoulder));

            c.SetButtonState(Xbox360Button.A, state.HasButton(ControllerButtons.A));
            c.SetButtonState(Xbox360Button.B, state.HasButton(ControllerButtons.B));
            c.SetButtonState(Xbox360Button.X, state.HasButton(ControllerButtons.X));
            c.SetButtonState(Xbox360Button.Y, state.HasButton(ControllerButtons.Y));

            c.SetSliderValue(Xbox360Slider.LeftTrigger, state.LeftTrigger);
            c.SetSliderValue(Xbox360Slider.RightTrigger, state.RightTrigger);

            c.SetAxisValue(Xbox360Axis.LeftThumbX, state.LeftThumbX);
            c.SetAxisValue(Xbox360Axis.LeftThumbY, state.LeftThumbY);
            c.SetAxisValue(Xbox360Axis.RightThumbX, state.RightThumbX);
            c.SetAxisValue(Xbox360Axis.RightThumbY, state.RightThumbY);

            c.SubmitReport();
        }
    }

    public void SendNeutralState()
    {
        lock (_sync)
        {
            SubmitNeutralLocked();
        }
    }

    public void DisconnectController()
    {
        lock (_sync)
        {
            if (_controller is not null)
            {
                try
                {
                    SubmitNeutralLocked();
                }
                catch
                {
                    // Best-effort neutral report before teardown.
                }

                try
                {
                    _controller.Disconnect();
                }
                catch
                {
                    // Ignore disconnect exceptions during cleanup.
                }
                finally
                {
                    _controller = null;
                    _userIndex = null;
                }
            }

            if (_client is not null)
            {
                try
                {
                    _client.Dispose();
                }
                catch
                {
                    // Ignore client dispose errors.
                }
                finally
                {
                    _client = null;
                }
            }
        }
    }

    public void Dispose()
    {
        lock (_sync)
        {
            if (_disposed)
            {
                return;
            }

            _disposed = true;
        }

        DisconnectController();
    }

    private void SubmitNeutralLocked()
    {
        if (_controller is null)
        {
            return;
        }

        _controller.ResetReport();
        _controller.SubmitReport();
    }
}
