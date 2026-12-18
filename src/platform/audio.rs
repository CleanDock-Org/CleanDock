//! Core Audio: default render endpoint volume/mute with change callbacks, set commands, and
//! automatic re-attach when the default output device changes (headphones, Bluetooth, docks...).
use crate::{bus::Event, types::AudioState};
use std::sync::mpsc;
use tokio::sync::broadcast::Sender;
use windows::{
    core::{implement, Result, PCWSTR},
    Win32::{
        Devices::FunctionDiscovery::PKEY_Device_FriendlyName,
        Media::Audio::{Endpoints::*, *},
        System::Com::{StructuredStorage::PropVariantToStringAlloc, *},
        UI::Shell::PropertiesSystem::PROPERTYKEY,
    },
};

pub enum AudioCmd { SetLevel(f32), ToggleMute, DeviceChanged }

#[implement(IAudioEndpointVolumeCallback)]
struct VolCb { tx: Sender<Event>, device: String }

impl IAudioEndpointVolumeCallback_Impl for VolCb_Impl {
    fn OnNotify(&self, p: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> Result<()> {
        if let Some(d) = unsafe { p.as_ref() } {
            let _ = self.tx.send(Event::Audio(AudioState { level: d.fMasterVolume, muted: d.bMuted.as_bool(), device: self.device.clone() }));
        }
        Ok(())
    }
}

#[implement(IMMNotificationClient)]
struct DevNotify { tx: mpsc::Sender<AudioCmd> }

impl IMMNotificationClient_Impl for DevNotify_Impl {
    fn OnDeviceStateChanged(&self, _: &PCWSTR, _: DEVICE_STATE) -> Result<()> { Ok(()) }
    fn OnDeviceAdded(&self, _: &PCWSTR) -> Result<()> { Ok(()) }
    fn OnDeviceRemoved(&self, _: &PCWSTR) -> Result<()> { Ok(()) }
    fn OnDefaultDeviceChanged(&self, flow: EDataFlow, role: ERole, _: &PCWSTR) -> Result<()> {
        if flow == eRender && role == eConsole { let _ = self.tx.send(AudioCmd::DeviceChanged); }
        Ok(())
    }
    fn OnPropertyValueChanged(&self, _: &PCWSTR, _: &PROPERTYKEY) -> Result<()> { Ok(()) }
}

unsafe fn friendly_name(dev: &IMMDevice) -> Result<String> {
    let store = dev.OpenPropertyStore(STGM_READ)?;
    let pv = store.GetValue(&PKEY_Device_FriendlyName)?;
    let s = PropVariantToStringAlloc(&pv)?;
    let name = s.to_string().unwrap_or_default();
    CoTaskMemFree(Some(s.0 as *const _));
    Ok(name)
}

struct Active { vol: IAudioEndpointVolume, cb: IAudioEndpointVolumeCallback }

unsafe fn attach(en: &IMMDeviceEnumerator, bus: &Sender<Event>) -> Result<Active> {
    let dev = en.GetDefaultAudioEndpoint(eRender, eConsole)?;
    let name = friendly_name(&dev).unwrap_or_default();
    let vol: IAudioEndpointVolume = dev.Activate(CLSCTX_ALL, None)?;
    let cb: IAudioEndpointVolumeCallback = VolCb { tx: bus.clone(), device: name.clone() }.into();
    vol.RegisterControlChangeNotify(&cb)?;
    let _ = bus.send(Event::Audio(AudioState { level: vol.GetMasterVolumeLevelScalar()?, muted: vol.GetMute()?.as_bool(), device: name }));
    Ok(Active { vol, cb })
}

pub fn spawn(bus: Sender<Event>) -> mpsc::Sender<AudioCmd> {
    let (tx, rx) = mpsc::channel::<AudioCmd>();
    let inner = tx.clone();
    std::thread::spawn(move || unsafe {
        if let Err(e) = run(bus, rx, inner) { tracing::error!("audio: {e}"); }
    });
    tx
}

unsafe fn run(bus: Sender<Event>, rx: mpsc::Receiver<AudioCmd>, self_tx: mpsc::Sender<AudioCmd>) -> Result<()> {
    let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    let en: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
    let client: IMMNotificationClient = DevNotify { tx: self_tx }.into();
    en.RegisterEndpointNotificationCallback(&client)?;
    let mut active = attach(&en, &bus).ok();
    while let Ok(cmd) = rx.recv() {
        match cmd {
            AudioCmd::DeviceChanged => {
                if let Some(a) = active.take() { let _ = a.vol.UnregisterControlChangeNotify(&a.cb); }
                active = attach(&en, &bus).ok();
            }
            AudioCmd::SetLevel(l) => if let Some(a) = &active { let _ = a.vol.SetMasterVolumeLevelScalar(l.clamp(0.0, 1.0), std::ptr::null()); },
            AudioCmd::ToggleMute => if let Some(a) = &active { let m = a.vol.GetMute()?.as_bool(); let _ = a.vol.SetMute(!m, std::ptr::null()); },
        }
    }
    Ok(())
}
