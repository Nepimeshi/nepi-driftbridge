using WindowsControllerBridge.Core.Models;

namespace WindowsControllerBridge.Core.Virtual;

/// <summary>
/// Abstraction over the virtual controller driver backend so ViGEmBus can be
/// replaced in the future without touching bridge orchestration or UI code.
/// </summary>
public interface IVirtualControllerBackend : IDisposable
{
    string BackendName { get; }
    bool IsBusConnected { get; }
    bool IsControllerCreated { get; }
    int? VirtualXInputSlot { get; }

    void Connect();
    void CreateXbox360Controller();
    void SubmitState(ControllerState state);
    void SendNeutralState();
    void DisconnectController();
}
