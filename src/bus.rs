//! Central event bus. Every subsystem publishes here; the UI subscribes.
use crate::types::*;
use std::sync::Arc;
use tokio::sync::broadcast;

#[derive(Clone, Debug)]
pub enum Event {
    Windows(Arc<Snapshot>),
    Power(PowerState),
    Audio(AudioState),
    Net(NetState),
    Bluetooth(Option<bool>),
    Theme { light: bool },
    Icon { key: String, size: [usize; 2], rgba: Arc<Vec<u8>> },
    BatteryHealth(Option<u8>),
    ClickAway,
    UpdateAvailable(crate::updater::Update),
}

#[derive(Clone)]
pub struct Bus(broadcast::Sender<Event>);

impl Bus {
    pub fn new() -> Self { Self(broadcast::channel(512).0) }
    pub fn sender(&self) -> broadcast::Sender<Event> { self.0.clone() }
    pub fn subscribe(&self) -> broadcast::Receiver<Event> { self.0.subscribe() }
}
