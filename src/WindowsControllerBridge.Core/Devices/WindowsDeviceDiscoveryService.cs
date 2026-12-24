using System.Runtime.InteropServices;
using System.Text;
using System.Text.RegularExpressions;
using WindowsControllerBridge.Core.Input;
using WindowsControllerBridge.Core.Models;

namespace WindowsControllerBridge.Core.Devices;

/// <summary>
/// Dynamically enumerates present HID/Xbox gaming controllers via SetupAPI and CfgMgr32
/// without hardcoding any single device as supported. Uses known VID/PID hints only for identification.
/// </summary>
public sealed partial class WindowsDeviceDiscoveryService : IDeviceDiscoveryService
{
    public const string KnownVirtualXbox360VidPid = "VID_045E&PID_028E";
    public const string KnownPhysicalHidHint = "VID_045E&PID_02FF";
    public const string KnownPhysicalUsbParentHint = "VID_20D6&PID_2028";

    private const uint DigcfPresent = 0x00000002;
    private const uint DigcfAllClasses = 0x00000004;
    private const uint SpdrpDeviceDesc = 0x00000000;
    private const uint SpdrpFriendlyName = 0x0000000C;
    private const uint SpdrpClass = 0x00000007;
    private const uint CrSuccess = 0;

    private readonly IPhysicalControllerInput _xinput;

    public WindowsDeviceDiscoveryService(IPhysicalControllerInput xinput)
    {
        _xinput = xinput;
    }

    public IReadOnlyList<PhysicalControllerDevice> EnumerateControllers()
    {
        var connectedSlots = _xinput.GetConnectedSlots();
        var results = new List<PhysicalControllerDevice>();
        var seenPaths = new HashSet<string>(StringComparer.OrdinalIgnoreCase);

        var devInfoSet = SetupDiGetClassDevs(IntPtr.Zero, null, IntPtr.Zero, DigcfPresent | DigcfAllClasses);
        if (devInfoSet == new IntPtr(-1) || devInfoSet == IntPtr.Zero)
        {
            return FallbackFromXInputOnly(connectedSlots);
        }

        try
        {
            var devInfoData = new SpDevInfoData
            {
                CbSize = (uint)Marshal.SizeOf<SpDevInfoData>(),
            };

            uint index = 0;
            while (SetupDiEnumDeviceInfo(devInfoSet, index, ref devInfoData))
            {
                index++;

                var instanceId = GetDeviceInstanceId(devInfoSet, ref devInfoData);
                if (string.IsNullOrWhiteSpace(instanceId) || !seenPaths.Add(instanceId))
                {
                    continue;
                }

                var isHidXInput = instanceId.StartsWith("HID\\", StringComparison.OrdinalIgnoreCase)
                    && (instanceId.Contains("IG_", StringComparison.OrdinalIgnoreCase)
                        || instanceId.Contains("VID_045E&PID_02FF", StringComparison.OrdinalIgnoreCase)
                        || instanceId.Contains("VID_045E&PID_028E", StringComparison.OrdinalIgnoreCase)
                        || instanceId.Contains("VID_045E&PID_02EA", StringComparison.OrdinalIgnoreCase)
                        || instanceId.Contains("VID_045E&PID_0B12", StringComparison.OrdinalIgnoreCase)
                        || instanceId.Contains("VID_045E&PID_0B00", StringComparison.OrdinalIgnoreCase)
                        || instanceId.Contains("VID_045E&PID_02D1", StringComparison.OrdinalIgnoreCase)
                        || instanceId.Contains("VID_045E&PID_02DD", StringComparison.OrdinalIgnoreCase));

                if (!isHidXInput)
                {
                    var deviceClass = GetRegistryProperty(devInfoSet, ref devInfoData, SpdrpClass);
                    var descCheck = GetRegistryProperty(devInfoSet, ref devInfoData, SpdrpDeviceDesc);
                    var isXboxComposite = string.Equals(deviceClass, "XboxComposite", StringComparison.OrdinalIgnoreCase)
                        || descCheck.Contains("XINPUT", StringComparison.OrdinalIgnoreCase);

                    if (!isXboxComposite || !instanceId.StartsWith("HID\\", StringComparison.OrdinalIgnoreCase))
                    {
                        continue;
                    }
                }

                var friendlyName = GetRegistryProperty(devInfoSet, ref devInfoData, SpdrpFriendlyName);
                if (string.IsNullOrWhiteSpace(friendlyName))
                {
                    friendlyName = GetRegistryProperty(devInfoSet, ref devInfoData, SpdrpDeviceDesc);
                }

                if (string.IsNullOrWhiteSpace(friendlyName))
                {
                    friendlyName = "Xbox / XInput Controller";
                }

                var (vid, pid) = ParseVidPid(instanceId);
                var usbParent = ResolveUsbParentFromDevInst(devInfoData.DevInst);
                var isVirtual = IsVirtualDeviceId(instanceId)
                    || (!string.IsNullOrEmpty(usbParent) && IsVirtualDeviceId(usbParent));

                var isKnownHint = !isVirtual && (
                    instanceId.Contains(KnownPhysicalHidHint, StringComparison.OrdinalIgnoreCase)
                    || (!string.IsNullOrEmpty(usbParent)
                        && usbParent.Contains(KnownPhysicalUsbParentHint, StringComparison.OrdinalIgnoreCase)));

                int? slot = null;
                if (!isVirtual && connectedSlots.Count > 0)
                {
                    // Prefer matching slot index from IG_0X when available.
                    var igMatch = IgSlotRegex().Match(instanceId);
                    if (igMatch.Success && int.TryParse(igMatch.Groups[1].Value, out var igSlot) && connectedSlots.Contains(igSlot))
                    {
                        slot = igSlot;
                    }
                    else
                    {
                        slot = connectedSlots[0];
                    }
                }

                results.Add(new PhysicalControllerDevice(
                    DeviceInstancePath: instanceId,
                    UsbParentInstancePath: usbParent,
                    FriendlyName: friendlyName,
                    Vid: vid,
                    Pid: pid,
                    XInputSlot: slot,
                    IsConnected: !isVirtual ? (slot.HasValue || connectedSlots.Count > 0) : true,
                    IsVirtualXbox360: isVirtual,
                    IsKnownPhysicalHint: isKnownHint));
            }
        }
        finally
        {
            SetupDiDestroyDeviceInfoList(devInfoSet);
        }

        // Physical controllers first, known hints first, virtual devices excluded from physical list.
        var physical = results
            .Where(d => !d.IsVirtualXbox360)
            .OrderByDescending(d => d.IsConnected)
            .ThenByDescending(d => d.IsKnownPhysicalHint)
            .ThenBy(d => d.XInputSlot ?? 99)
            .ThenBy(d => d.FriendlyName, StringComparer.OrdinalIgnoreCase)
            .ToList();

        if (physical.Count == 0 && connectedSlots.Count > 0)
        {
            return FallbackFromXInputOnly(connectedSlots);
        }

        return physical;
    }

    public IReadOnlyList<PhysicalControllerDevice> EnumerateVirtualControllers()
    {
        var results = new List<PhysicalControllerDevice>();
        var seen = new HashSet<string>(StringComparer.OrdinalIgnoreCase);

        var devInfoSet = SetupDiGetClassDevs(IntPtr.Zero, null, IntPtr.Zero, DigcfPresent | DigcfAllClasses);
        if (devInfoSet == new IntPtr(-1) || devInfoSet == IntPtr.Zero)
        {
            return results;
        }

        try
        {
            var devInfoData = new SpDevInfoData
            {
                CbSize = (uint)Marshal.SizeOf<SpDevInfoData>(),
            };

            uint index = 0;
            while (SetupDiEnumDeviceInfo(devInfoSet, index, ref devInfoData))
            {
                index++;
                var instanceId = GetDeviceInstanceId(devInfoSet, ref devInfoData);
                if (!IsVirtualDeviceId(instanceId) || !seen.Add(instanceId))
                {
                    continue;
                }

                var friendlyName = GetRegistryProperty(devInfoSet, ref devInfoData, SpdrpFriendlyName);
                if (string.IsNullOrWhiteSpace(friendlyName))
                {
                    friendlyName = GetRegistryProperty(devInfoSet, ref devInfoData, SpdrpDeviceDesc);
                }

                if (string.IsNullOrWhiteSpace(friendlyName))
                {
                    friendlyName = "Virtual Xbox 360 Controller";
                }

                var (vid, pid) = ParseVidPid(instanceId);
                results.Add(new PhysicalControllerDevice(
                    DeviceInstancePath: instanceId,
                    UsbParentInstancePath: ResolveUsbParentFromDevInst(devInfoData.DevInst),
                    FriendlyName: friendlyName,
                    Vid: vid,
                    Pid: pid,
                    XInputSlot: null,
                    IsConnected: true,
                    IsVirtualXbox360: true,
                    IsKnownPhysicalHint: false));
            }
        }
        finally
        {
            SetupDiDestroyDeviceInfoList(devInfoSet);
        }

        return results;
    }

    public bool IsVirtualXbox360Present()
    {
        var devInfoSet = SetupDiGetClassDevs(IntPtr.Zero, null, IntPtr.Zero, DigcfPresent | DigcfAllClasses);
        if (devInfoSet == new IntPtr(-1) || devInfoSet == IntPtr.Zero)
        {
            return false;
        }

        try
        {
            var devInfoData = new SpDevInfoData
            {
                CbSize = (uint)Marshal.SizeOf<SpDevInfoData>(),
            };

            uint index = 0;
            while (SetupDiEnumDeviceInfo(devInfoSet, index, ref devInfoData))
            {
                index++;
                var instanceId = GetDeviceInstanceId(devInfoSet, ref devInfoData);
                if (IsVirtualDeviceId(instanceId))
                {
                    return true;
                }
            }
        }
        finally
        {
            SetupDiDestroyDeviceInfoList(devInfoSet);
        }

        return false;
    }

    public string? ResolveUsbParentPath(string hidDeviceInstancePath)
    {
        if (string.IsNullOrWhiteSpace(hidDeviceInstancePath))
        {
            return null;
        }

        if (CM_Locate_DevNode(out var devInst, hidDeviceInstancePath, 0) != CrSuccess)
        {
            return null;
        }

        return ResolveUsbParentFromDevInst(devInst);
    }

    public static bool IsVirtualDeviceId(string? deviceInstancePath)
    {
        return !string.IsNullOrWhiteSpace(deviceInstancePath)
            && deviceInstancePath.Contains(KnownVirtualXbox360VidPid, StringComparison.OrdinalIgnoreCase);
    }

    public static (string Vid, string Pid) ParseVidPid(string instanceId)
    {
        var vidMatch = VidRegex().Match(instanceId);
        var pidMatch = PidRegex().Match(instanceId);
        return (
            vidMatch.Success ? vidMatch.Groups[1].Value.ToUpperInvariant() : string.Empty,
            pidMatch.Success ? pidMatch.Groups[1].Value.ToUpperInvariant() : string.Empty);
    }

    private static string? ResolveUsbParentFromDevInst(uint devInst)
    {
        var current = devInst;
        string? bestUsbParent = null;

        for (var depth = 0; depth < 6; depth++)
        {
            if (CM_Get_Parent(out var parent, current, 0) != CrSuccess || parent == 0)
            {
                break;
            }

            var sb = new StringBuilder(512);
            if (CM_Get_Device_ID(parent, sb, sb.Capacity, 0) != CrSuccess)
            {
                break;
            }

            var parentId = sb.ToString();
            if (parentId.StartsWith("USB\\", StringComparison.OrdinalIgnoreCase)
                && parentId.Contains("VID_", StringComparison.OrdinalIgnoreCase))
            {
                // Keep walking up to capture the USB base-container (prefer non-IG_00 parent over child interface).
                bestUsbParent = parentId;
                if (!parentId.Contains("&IG_", StringComparison.OrdinalIgnoreCase)
                    && !parentId.Contains("&MI_", StringComparison.OrdinalIgnoreCase))
                {
                    break;
                }
            }

            current = parent;
        }

        return bestUsbParent;
    }

    private static List<PhysicalControllerDevice> FallbackFromXInputOnly(IReadOnlyList<int> connectedSlots)
    {
        return connectedSlots.Select(slot => new PhysicalControllerDevice(
            DeviceInstancePath: $"XINPUT\\SLOT_{slot}",
            UsbParentInstancePath: null,
            FriendlyName: $"Xbox / XInput Controller (Slot {slot})",
            Vid: string.Empty,
            Pid: string.Empty,
            XInputSlot: slot,
            IsConnected: true,
            IsVirtualXbox360: false,
            IsKnownPhysicalHint: false)).ToList();
    }

    private static string GetDeviceInstanceId(IntPtr devInfoSet, ref SpDevInfoData devInfoData)
    {
        var sb = new StringBuilder(512);
        return SetupDiGetDeviceInstanceId(devInfoSet, ref devInfoData, sb, (uint)sb.Capacity, out _)
            ? sb.ToString()
            : string.Empty;
    }

    private static string GetRegistryProperty(IntPtr devInfoSet, ref SpDevInfoData devInfoData, uint property)
    {
        var buffer = new byte[1024];
        if (!SetupDiGetDeviceRegistryProperty(devInfoSet, ref devInfoData, property, out _, buffer, (uint)buffer.Length, out var requiredSize))
        {
            return string.Empty;
        }

        if (requiredSize <= 2)
        {
            return string.Empty;
        }

        return Encoding.Unicode.GetString(buffer, 0, (int)Math.Min(requiredSize, buffer.Length)).TrimEnd('\0');
    }

    [GeneratedRegex(@"VID_([0-9A-Fa-f]{4})", RegexOptions.IgnoreCase)]
    private static partial Regex VidRegex();

    [GeneratedRegex(@"PID_([0-9A-Fa-f]{4})", RegexOptions.IgnoreCase)]
    private static partial Regex PidRegex();

    [GeneratedRegex(@"IG_([0-9]+)", RegexOptions.IgnoreCase)]
    private static partial Regex IgSlotRegex();

    [StructLayout(LayoutKind.Sequential)]
    private struct SpDevInfoData
    {
        public uint CbSize;
        public Guid ClassGuid;
        public uint DevInst;
        public IntPtr Reserved;
    }

    [DllImport("setupapi.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    private static extern IntPtr SetupDiGetClassDevs(
        IntPtr classGuid,
        string? enumerator,
        IntPtr hwndParent,
        uint flags);

    [DllImport("setupapi.dll", SetLastError = true)]
    private static extern bool SetupDiEnumDeviceInfo(
        IntPtr deviceInfoSet,
        uint memberIndex,
        ref SpDevInfoData deviceInfoData);

    [DllImport("setupapi.dll", SetLastError = true)]
    private static extern bool SetupDiDestroyDeviceInfoList(IntPtr deviceInfoSet);

    [DllImport("setupapi.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    private static extern bool SetupDiGetDeviceInstanceId(
        IntPtr deviceInfoSet,
        ref SpDevInfoData deviceInfoData,
        StringBuilder deviceInstanceId,
        uint deviceInstanceIdSize,
        out uint requiredSize);

    [DllImport("setupapi.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    private static extern bool SetupDiGetDeviceRegistryProperty(
        IntPtr deviceInfoSet,
        ref SpDevInfoData deviceInfoData,
        uint property,
        out uint propertyRegDataType,
        byte[] propertyBuffer,
        uint propertyBufferSize,
        out uint requiredSize);

    [DllImport("cfgmgr32.dll", CharSet = CharSet.Unicode)]
    private static extern uint CM_Locate_DevNode(out uint pdnDevInst, string pDeviceID, uint ulFlags);

    [DllImport("cfgmgr32.dll")]
    private static extern uint CM_Get_Parent(out uint pdnDevInst, uint dnDevInst, uint ulFlags);

    [DllImport("cfgmgr32.dll", CharSet = CharSet.Unicode)]
    private static extern uint CM_Get_Device_ID(uint dnDevInst, StringBuilder buffer, int bufferLen, uint ulFlags);
}
