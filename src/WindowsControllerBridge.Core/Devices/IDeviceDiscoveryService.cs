using WindowsControllerBridge.Core.Models;

namespace WindowsControllerBridge.Core.Devices;

public interface IDeviceDiscoveryService
{
    IReadOnlyList<PhysicalControllerDevice> EnumerateControllers();
    IReadOnlyList<PhysicalControllerDevice> EnumerateVirtualControllers() => [];
    bool IsVirtualXbox360Present();
    string? ResolveUsbParentPath(string hidDeviceInstancePath);
}
