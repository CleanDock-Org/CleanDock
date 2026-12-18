//! Battery/AC via GetSystemPowerStatus, refreshed by power-setting notifications (no polling).
use crate::{bus::Event, types::PowerState};
use std::sync::OnceLock;
use tokio::sync::broadcast::Sender;
use windows::{
    core::{w, Result},
    Win32::{
        Foundation::*,
        System::{LibraryLoader::GetModuleHandleW, Power::*, SystemServices::*},
        UI::WindowsAndMessaging::*,
    },
};

static TX: OnceLock<Sender<Event>> = OnceLock::new();

pub fn read() -> Option<PowerState> {
    let mut s = SYSTEM_POWER_STATUS::default();
    unsafe { GetSystemPowerStatus(&mut s).ok()?; }
    Some(PowerState {
        percent: (s.BatteryLifePercent != 255).then_some(s.BatteryLifePercent),
        ac_online: s.ACLineStatus == 1,
        charging: s.BatteryFlag & 8 != 0,
        secs_remaining: (s.BatteryLifeTime != u32::MAX).then_some(s.BatteryLifeTime),
    })
}

unsafe extern "system" fn wndproc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if m == WM_POWERBROADCAST && (w.0 as u32 == PBT_POWERSETTINGCHANGE || w.0 as u32 == PBT_APMPOWERSTATUSCHANGE) {
        if let (Some(tx), Some(p)) = (TX.get(), read()) { let _ = tx.send(Event::Power(p)); }
        return LRESULT(1);
    }
    DefWindowProcW(h, m, w, l)
}

pub fn spawn(tx: Sender<Event>) {
    let _ = TX.set(tx.clone());
    if let Some(p) = read() { let _ = tx.send(Event::Power(p)); }
    std::thread::spawn(|| unsafe { if let Err(e) = run() { tracing::error!("power sink: {e}"); } });
}

unsafe fn run() -> Result<()> {
    let hinst = GetModuleHandleW(None)?;
    let class = w!("CleanDockPowerSink");
    let wc = WNDCLASSW { lpfnWndProc: Some(wndproc), hInstance: hinst.into(), lpszClassName: class, ..Default::default() };
    RegisterClassW(&wc);
    let hwnd = CreateWindowExW(WINDOW_EX_STYLE(0), class, w!(""), WINDOW_STYLE(0), 0, 0, 0, 0, HWND_MESSAGE, None, hinst, None)?;
    let h = HANDLE(hwnd.0);
    RegisterPowerSettingNotification(h, &GUID_ACDC_POWER_SOURCE, DEVICE_NOTIFY_WINDOW_HANDLE)?;
    RegisterPowerSettingNotification(h, &GUID_BATTERY_PERCENTAGE_REMAINING, DEVICE_NOTIFY_WINDOW_HANDLE)?;
    let mut msg = MSG::default();
    while GetMessageW(&mut msg, None, 0, 0).as_bool() { DispatchMessageW(&msg); }
    Ok(())
}
