//! Battery health = FullChargedCapacity / DesignedCapacity via the battery class driver (SetupAPI + IOCTL).
use std::ffi::c_void;
use windows::{
    core::PCWSTR,
    Win32::{
        Devices::DeviceAndDriverInstallation::*,
        Foundation::*,
        Storage::FileSystem::*,
        System::{Power::*, IO::DeviceIoControl},
    },
};

pub fn health_percent() -> Option<u8> {
    unsafe {
        let set = SetupDiGetClassDevsW(Some(&GUID_DEVICE_BATTERY), None, None, DIGCF_PRESENT | DIGCF_DEVICEINTERFACE).ok()?;
        let r = query(set);
        let _ = SetupDiDestroyDeviceInfoList(set);
        r
    }
}

unsafe fn query(set: HDEVINFO) -> Option<u8> {
    let mut did = SP_DEVICE_INTERFACE_DATA { cbSize: std::mem::size_of::<SP_DEVICE_INTERFACE_DATA>() as u32, ..Default::default() };
    SetupDiEnumDeviceInterfaces(set, None, &GUID_DEVICE_BATTERY, 0, &mut did).ok()?;
    let mut need = 0u32;
    let _ = SetupDiGetDeviceInterfaceDetailW(set, &did, None, 0, Some(&mut need), None); // sizing call, expected to fail
    if need == 0 { return None; }
    let mut buf = vec![0u8; need as usize];
    let detail = buf.as_mut_ptr() as *mut SP_DEVICE_INTERFACE_DETAIL_DATA_W;
    (*detail).cbSize = std::mem::size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
    SetupDiGetDeviceInterfaceDetailW(set, &did, Some(detail), need, None, None).ok()?;
    let h = CreateFileW(
        PCWSTR((*detail).DevicePath.as_ptr()), (GENERIC_READ | GENERIC_WRITE).0,
        FILE_SHARE_READ | FILE_SHARE_WRITE, None, OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, None,
    ).ok()?;
    let out = (|| {
        let wait = 0u32;
        let mut tag = 0u32;
        let mut ret = 0u32;
        DeviceIoControl(h, IOCTL_BATTERY_QUERY_TAG, Some(&wait as *const u32 as *const c_void), 4, Some(&mut tag as *mut u32 as *mut c_void), 4, Some(&mut ret), None).ok()?;
        let q = BATTERY_QUERY_INFORMATION { BatteryTag: tag, InformationLevel: BatteryInformation, AtRate: 0 };
        let mut info = BATTERY_INFORMATION::default();
        DeviceIoControl(
            h, IOCTL_BATTERY_QUERY_INFORMATION,
            Some(&q as *const _ as *const c_void), std::mem::size_of::<BATTERY_QUERY_INFORMATION>() as u32,
            Some(&mut info as *mut _ as *mut c_void), std::mem::size_of::<BATTERY_INFORMATION>() as u32,
            Some(&mut ret), None,
        ).ok()?;
        if info.DesignedCapacity == 0 || info.FullChargedCapacity == 0 { return None; }
        Some(((info.FullChargedCapacity as f32 / info.DesignedCapacity as f32) * 100.0).round().min(100.0) as u8)
    })();
    let _ = CloseHandle(h);
    out
}
