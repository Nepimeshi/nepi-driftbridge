use std::collections::HashSet;
use std::ffi::OsString;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
    CM_Get_Device_IDW, CM_Get_Parent, CM_Locate_DevNodeW, SetupDiDestroyDeviceInfoList,
    SetupDiEnumDeviceInfo, SetupDiGetClassDevsW, SetupDiGetDeviceInstanceIdW,
    SetupDiGetDeviceRegistryPropertyW, CR_SUCCESS, DIGCF_ALLCLASSES, DIGCF_PRESENT,
    SPDRP_CLASS, SPDRP_DEVICEDESC, SPDRP_FRIENDLYNAME, SP_DEVINFO_DATA,
};
use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
use crate::xinput::PhysicalControllerInput;

pub const KNOWN_VIRTUAL_VID_PID: &str = "VID_045E&PID_028E";
pub const KNOWN_PHYSICAL_HINT: &str = "VID_045E&PID_02FF";
pub const KNOWN_USB_PARENT_HINT: &str = "VID_20D6&PID_2028";

#[derive(Debug, Clone)]
pub struct ControllerDevice {
    pub instance_path: String,
    pub usb_parent_path: Option<String>,
    pub friendly_name: String,
    pub vid: String,
    pub pid: String,
    pub xinput_slot: Option<u32>,
    pub connected: bool,
    pub is_virtual: bool,
    pub is_known_hint: bool,
}

impl ControllerDevice {
    pub fn display_name(&self) -> String {
        let slot = self
            .xinput_slot
            .map(|s| format!("Slot {s}"))
            .unwrap_or_else(|| "HID".into());
        if !self.vid.is_empty() && !self.pid.is_empty() {
            format!("{} ({}:{}) - {}", self.friendly_name, self.vid, self.pid, slot)
        } else {
            format!("{} - {}", self.friendly_name, slot)
        }
    }
}

pub fn is_virtual_device_id(id: &str) -> bool {
    id.to_ascii_uppercase().contains(KNOWN_VIRTUAL_VID_PID)
}

pub fn parse_vid_pid(id: &str) -> (String, String) {
    let upper = id.to_ascii_uppercase();
    let vid = extract_hex_after(&upper, "VID_").unwrap_or_default();
    let pid = extract_hex_after(&upper, "PID_").unwrap_or_default();
    (vid, pid)
}

fn extract_hex_after(text: &str, marker: &str) -> Option<String> {
    let pos = text.find(marker)?;
    let slice = text.get(pos + marker.len()..pos + marker.len() + 4)?;
    if slice.chars().all(|c| c.is_ascii_hexdigit()) {
        Some(slice.to_string())
    } else {
        None
    }
}

fn extract_ig_slot(id: &str) -> Option<u32> {
    let upper = id.to_ascii_uppercase();
    let pos = upper.find("IG_")?;
    let digits: String = upper[pos + 3..]
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    digits.parse::<u32>().ok()
}

pub fn enumerate_devices(input: &dyn PhysicalControllerInput) -> (Vec<ControllerDevice>, Vec<ControllerDevice>) {
    let connected_slots = input.connected_slots();
    let mut physical = Vec::new();
    let mut virtuals = Vec::new();
    let mut seen = HashSet::new();

    unsafe {
        let info_set = SetupDiGetClassDevsW(
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null_mut(),
            DIGCF_PRESENT | DIGCF_ALLCLASSES,
        );
        if info_set != INVALID_HANDLE_VALUE as isize && info_set != 0 {
            let mut dev_info: SP_DEVINFO_DATA = std::mem::zeroed();
            dev_info.cbSize = std::mem::size_of::<SP_DEVINFO_DATA>() as u32;
            let mut idx = 0u32;

            while SetupDiEnumDeviceInfo(info_set, idx, &mut dev_info) != 0 {
                idx += 1;
                let instance_id = get_instance_id(info_set, &mut dev_info);
                if instance_id.is_empty() || !seen.insert(instance_id.to_ascii_uppercase()) {
                    continue;
                }

                let upper = instance_id.to_ascii_uppercase();
                let is_hid = upper.starts_with("HID\\");
                let is_virt = is_virtual_device_id(&upper);

                if is_virt {
                    let name = get_friendly_or_desc(info_set, &mut dev_info, "Virtual Xbox 360 Controller");
                    let (vid, pid) = parse_vid_pid(&instance_id);
                    virtuals.push(ControllerDevice {
                        usb_parent_path: resolve_usb_parent_from_devinst(dev_info.DevInst),
                        instance_path: instance_id,
                        friendly_name: name,
                        vid,
                        pid,
                        xinput_slot: None,
                        connected: true,
                        is_virtual: true,
                        is_known_hint: false,
                    });
                    continue;
                }

                if !is_hid {
                    continue;
                }

                let is_xinput_hid = upper.contains("IG_")
                    || upper.contains("VID_045E&PID_02FF")
                    || upper.contains("VID_045E&PID_02EA")
                    || upper.contains("VID_045E&PID_0B12")
                    || upper.contains("VID_045E&PID_0B00")
                    || upper.contains("VID_045E&PID_02D1")
                    || upper.contains("VID_045E&PID_02DD");

                if !is_xinput_hid {
                    let cls = get_reg_prop(info_set, &mut dev_info, SPDRP_CLASS);
                    let desc = get_reg_prop(info_set, &mut dev_info, SPDRP_DEVICEDESC);
                    if !cls.eq_ignore_ascii_case("XboxComposite") && !desc.to_ascii_uppercase().contains("XINPUT") {
                        continue;
                    }
                }

                let usb_parent = resolve_usb_parent_from_devinst(dev_info.DevInst);
                let is_known = upper.contains(KNOWN_PHYSICAL_HINT)
                    || usb_parent
                        .as_deref()
                        .map(|p| p.to_ascii_uppercase().contains(KNOWN_USB_PARENT_HINT))
                        .unwrap_or(false);
                let name = get_friendly_or_desc(info_set, &mut dev_info, "Xbox / XInput Controller");
                let (vid, pid) = parse_vid_pid(&instance_id);

                let slot = if !connected_slots.is_empty() {
                    if let Some(ig) = extract_ig_slot(&instance_id) {
                        if connected_slots.contains(&ig) {
                            Some(ig)
                        } else {
                            Some(connected_slots[0])
                        }
                    } else {
                        Some(connected_slots[0])
                    }
                } else {
                    None
                };

                physical.push(ControllerDevice {
                    instance_path: instance_id,
                    usb_parent_path: usb_parent,
                    friendly_name: name,
                    vid,
                    pid,
                    xinput_slot: slot,
                    connected: slot.is_some(),
                    is_virtual: false,
                    is_known_hint: is_known,
                });
            }

            SetupDiDestroyDeviceInfoList(info_set);
        }
    }

    physical.sort_by(|a, b| {
        b.connected
            .cmp(&a.connected)
            .then_with(|| b.is_known_hint.cmp(&a.is_known_hint))
            .then_with(|| a.xinput_slot.unwrap_or(99).cmp(&b.xinput_slot.unwrap_or(99)))
            .then_with(|| a.friendly_name.cmp(&b.friendly_name))
    });

    if physical.is_empty() {
        for slot in connected_slots {
            physical.push(ControllerDevice {
                instance_path: format!("XINPUT\\SLOT_{slot}"),
                usb_parent_path: None,
                friendly_name: format!("Xbox Controller (Slot {slot})"),
                vid: String::new(),
                pid: String::new(),
                xinput_slot: Some(slot),
                connected: true,
                is_virtual: false,
                is_known_hint: false,
            });
        }
    }

    (physical, virtuals)
}

pub fn is_virtual_xbox360_present(input: &dyn PhysicalControllerInput) -> bool {
    let (_, virtuals) = enumerate_devices(input);
    !virtuals.is_empty()
}

pub fn resolve_usb_parent_path(hid_path: &str) -> Option<String> {
    if hid_path.is_empty() {
        return None;
    }
    let wide: Vec<u16> = OsString::from(hid_path)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        let mut dev_inst = 0u32;
        if CM_Locate_DevNodeW(&mut dev_inst, wide.as_ptr(), 0) != CR_SUCCESS {
            return None;
        }
        resolve_usb_parent_from_devinst(dev_inst)
    }
}

unsafe fn resolve_usb_parent_from_devinst(mut current: u32) -> Option<String> {
    let mut best = None;
    for _ in 0..6 {
        let mut parent = 0u32;
        if CM_Get_Parent(&mut parent, current, 0) != CR_SUCCESS || parent == 0 {
            break;
        }
        let mut buf = [0u16; 512];
        if CM_Get_Device_IDW(parent, buf.as_mut_ptr(), buf.len() as u32, 0) != CR_SUCCESS {
            break;
        }
        let parent_id = wide_to_string(&buf);
        let upper = parent_id.to_ascii_uppercase();
        if upper.starts_with("USB\\") && upper.contains("VID_") {
            best = Some(parent_id);
            if !upper.contains("&IG_") && !upper.contains("&MI_") {
                break;
            }
        }
        current = parent;
    }
    best
}

unsafe fn get_instance_id(info_set: isize, dev_info: &mut SP_DEVINFO_DATA) -> String {
    let mut buf = [0u16; 512];
    let mut required = 0u32;
    if SetupDiGetDeviceInstanceIdW(info_set, dev_info, buf.as_mut_ptr(), buf.len() as u32, &mut required) != 0 {
        wide_to_string(&buf)
    } else {
        String::new()
    }
}

unsafe fn get_friendly_or_desc(info_set: isize, dev_info: &mut SP_DEVINFO_DATA, fallback: &str) -> String {
    let name = get_reg_prop(info_set, dev_info, SPDRP_FRIENDLYNAME);
    if !name.is_empty() {
        return name;
    }
    let desc = get_reg_prop(info_set, dev_info, SPDRP_DEVICEDESC);
    if !desc.is_empty() {
        return desc;
    }
    fallback.to_string()
}

unsafe fn get_reg_prop(info_set: isize, dev_info: &mut SP_DEVINFO_DATA, prop: u32) -> String {
    let mut buf = [0u8; 1024];
    let mut reg_type = 0u32;
    let mut required = 0u32;
    if SetupDiGetDeviceRegistryPropertyW(
        info_set,
        dev_info,
        prop,
        &mut reg_type,
        buf.as_mut_ptr(),
        buf.len() as u32,
        &mut required,
    ) == 0
        || required <= 2
    {
        return String::new();
    }
    let units = (required as usize / 2).min(buf.len() / 2);
    let mut wide = Vec::with_capacity(units);
    for i in 0..units {
        wide.push(u16::from_le_bytes([buf[i * 2], buf[i * 2 + 1]]));
    }
    wide_to_string(&wide)
}

fn wide_to_string(buf: &[u16]) -> String {
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    OsString::from_wide(&buf[..len]).to_string_lossy().into_owned()
}
