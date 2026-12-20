//! Core Audio: query the current default endpoint on each refresh/command.
//! No privileged service or undocumented output-device switching API.
use crate::{
    bus::Event,
    types::{AudioOutput, AudioState},
};
use std::sync::mpsc;
use tokio::sync::broadcast::Sender;
use windows::{
    core::Result,
    Win32::{
        Devices::FunctionDiscovery::PKEY_Device_FriendlyName,
        Media::Audio::{Endpoints::*, *},
        System::Com::{StructuredStorage::PropVariantToStringAlloc, *},
    },
};

pub enum AudioCmd {
    SetLevel(f32),
    ToggleMute,
    Refresh,
}

unsafe fn endpoint() -> Result<(IMMDevice, IAudioEndpointVolume)> {
    let en: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
    let dev = en
        .GetDefaultAudioEndpoint(eRender, eConsole)
        .or_else(|_| en.GetDefaultAudioEndpoint(eRender, eMultimedia))?;
    let vol: IAudioEndpointVolume = dev.Activate(CLSCTX_ALL, None)?;
    Ok((dev, vol))
}

unsafe fn friendly_name(dev: &IMMDevice) -> Result<String> {
    let store = dev.OpenPropertyStore(STGM_READ)?;
    let pv = store.GetValue(&PKEY_Device_FriendlyName)?;
    let s = PropVariantToStringAlloc(&pv)?;
    let name = s.to_string().unwrap_or_default();
    CoTaskMemFree(Some(s.0 as *const _));
    Ok(name)
}

unsafe fn outputs() -> Result<Vec<AudioOutput>> {
    let en: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
    let id = |dev: &IMMDevice| -> Option<String> {
        let p = dev.GetId().ok()?;
        let text = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        text
    };
    let default = en
        .GetDefaultAudioEndpoint(eRender, eConsole)
        .or_else(|_| en.GetDefaultAudioEndpoint(eRender, eMultimedia))
        .ok()
        .and_then(|d| id(&d));
    let devices = en.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
    let mut result = vec![];
    for i in 0..devices.GetCount()? {
        let dev = devices.Item(i)?;
        result.push(AudioOutput {
            name: friendly_name(&dev).unwrap_or_else(|_| "Audio output".into()),
            current: default.is_some() && id(&dev) == default,
        });
    }
    result.sort_by(|a, b| b.current.cmp(&a.current).then(a.name.cmp(&b.name)));
    Ok(result)
}
unsafe fn snapshot() -> Result<AudioState> {
    let (dev, vol) = endpoint()?;
    Ok(AudioState {
        level: vol.GetMasterVolumeLevelScalar()?,
        muted: vol.GetMute()?.as_bool(),
        device: friendly_name(&dev).unwrap_or_else(|_| "Default output".into()),
        available: true,
    })
}

unsafe fn apply(cmd: AudioCmd) -> Result<()> {
    match cmd {
        AudioCmd::Refresh => Ok(()),
        AudioCmd::SetLevel(level) => endpoint()?
            .1
            .SetMasterVolumeLevelScalar(level.clamp(0.0, 1.0), std::ptr::null()),
        AudioCmd::ToggleMute => {
            let (_, vol) = endpoint()?;
            vol.SetMute(!vol.GetMute()?.as_bool(), std::ptr::null())
        }
    }
}

pub fn spawn(bus: Sender<Event>) -> mpsc::Sender<AudioCmd> {
    let (tx, rx) = mpsc::channel::<AudioCmd>();
    std::thread::spawn(move || unsafe {
        if CoInitializeEx(None, COINIT_MULTITHREADED).is_err() {
            let _ = bus.send(Event::Notice("Could not initialize Windows audio.".into()));
            return;
        }
        let mut previous = None;
        let mut previous_outputs = None;
        let mut command: Option<AudioCmd> = None;
        let mut outputs_at: Option<std::time::Instant> = None;
        loop {
            if let Some(cmd) = command.take() {
                if let Err(e) = apply(cmd) {
                    let _ = bus.send(Event::Notice(format!("Audio control unavailable: {e}")));
                }
                previous = None; // always confirm the real endpoint after a change
                outputs_at = None;
            }
            let current = snapshot().unwrap_or_default();
            if previous.as_ref() != Some(&current) {
                let _ = bus.send(Event::Audio(current.clone()));
                previous = Some(current);
            }
            if outputs_at.is_none_or(|at| at.elapsed() >= super::resource_poll(2, 10, 20)) {
                let list = outputs().unwrap_or_default();
                if previous_outputs.as_ref() != Some(&list) {
                    let _ = bus.send(Event::AudioOutputs(list.clone()));
                    previous_outputs = Some(list);
                }
                outputs_at = Some(std::time::Instant::now());
            }
            match rx.recv_timeout(super::resource_poll(1, 3, 6)) {
                Ok(cmd) => command = Some(cmd),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(_) => break,
            }
        }
        CoUninitialize();
    });
    tx
}
