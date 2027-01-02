//! Discovery is read-only. No discovered host device is offered to the test writer.
#[cfg(not(target_os = "macos"))]
use serde_json::json;
use serde_json::Value;
#[cfg(target_os = "linux")]
pub mod linux;

pub fn devices() -> Vec<Value> {
    #[cfg(target_os="linux")]
    return linux::all().unwrap_or_else(|_|vec![json!({"model":"Linux storage","reason":"Cannot resolve sysfs. Hardware writes blocked."})]);
    #[cfg(target_os = "macos")]
    {
        crate::usb::devices()
    }
    #[cfg(windows)]
    {
        use std::ptr::{null, null_mut};
        use windows_sys::Win32::Devices::DeviceAndDriverInstallation::*;
        let mut result = vec![];
        // SAFETY: SetupAPI owns the handle until DestroyDeviceInfoList.
        // No device is opened. Every output buffer is bounded in bytes.
        unsafe {
            let set =
                SetupDiGetClassDevsW(&GUID_DEVCLASS_DISKDRIVE, null(), null_mut(), DIGCF_PRESENT);
            if set == -1 {
                return vec![json!({"model":"Storage","reason":"SetupAPI unavailable. Blocked."})];
            }
            for i in 0..1024 {
                let mut data: SP_DEVINFO_DATA = std::mem::zeroed();
                data.cbSize = std::mem::size_of_val(&data) as u32;
                if SetupDiEnumDeviceInfo(set, i, &mut data) == 0 {
                    break;
                }
                let mut buf = [0u16; 512];
                let model = if SetupDiGetDeviceRegistryPropertyW(
                    set,
                    &data,
                    SPDRP_FRIENDLYNAME,
                    null_mut(),
                    buf.as_mut_ptr().cast(),
                    std::mem::size_of_val(&buf) as u32,
                    null_mut(),
                ) != 0
                {
                    String::from_utf16_lossy(buf.split(|v| *v == 0).next().unwrap_or_default())
                } else {
                    "Unknown disk".into()
                };
                result.push(json!({"model":model,"eligible":false,"reason":"Volume extents and locks unverified. Blocked."}));
            }
            SetupDiDestroyDeviceInfoList(set);
        }
        result
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    vec![]
}
