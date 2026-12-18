//! Read aggregate design/full capacity through WinRT. Unlike opening a battery
//! driver for write access, this works with the user's ordinary privileges.
use windows::Devices::Power::Battery;

pub fn health_percent() -> Option<u8> {
    let report = Battery::AggregateBattery().ok()?.GetReport().ok()?;
    let design = report.DesignCapacityInMilliwattHours().ok()?.Value().ok()?;
    let full = report
        .FullChargeCapacityInMilliwattHours()
        .ok()?
        .Value()
        .ok()?;
    if design <= 0 || full <= 0 {
        return None;
    }
    Some(
        ((full as f64 / design as f64) * 100.0)
            .round()
            .clamp(0.0, 100.0) as u8,
    )
}
