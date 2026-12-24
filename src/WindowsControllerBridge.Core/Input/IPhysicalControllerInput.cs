using WindowsControllerBridge.Core.Models;

namespace WindowsControllerBridge.Core.Input;

public interface IPhysicalControllerInput
{
    bool TryGetState(int userIndex, out ControllerState state);
    IReadOnlyList<int> GetConnectedSlots();
}
