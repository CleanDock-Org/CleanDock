//! Fail closed when no supported direct Windows toggle is available.
use eframe::egui::Context;
use std::sync::mpsc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Switch {
    Airplane,
    NightLight,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Switches {
    pub airplane: Option<bool>,
    pub night_light: Option<bool>,
    pub pending: Option<Switch>,
}
impl Switches {
    pub fn set(&mut self, which: Switch, value: Option<bool>) {
        match which {
            Switch::Airplane => self.airplane = value,
            Switch::NightLight => self.night_light = value,
        }
    }
}
pub type Reply = (Switch, Result<bool, String>);

// Do not open the native shell flyout or write private registry state.
fn toggle(which: Switch) -> Result<bool, String> {
    let title = match which {
        Switch::Airplane => "Airplane mode",
        Switch::NightLight => "Night light",
    };
    Err(format!(
        "{title}: direct control is unavailable. Right-click the tile to open Windows Settings."
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unsupported_switches_fail_closed() {
        assert!(toggle(Switch::Airplane).is_err());
        assert!(toggle(Switch::NightLight).is_err());
    }
}

pub fn spawn(ctx: Context) -> (mpsc::Sender<Switch>, mpsc::Receiver<Reply>) {
    let (tx, rx) = mpsc::channel();
    let (reply, result) = mpsc::channel();
    std::thread::spawn(move || {
        while let Ok(which) = rx.recv() {
            let state = toggle(which);
            if reply.send((which, state)).is_err() {
                break;
            }
            ctx.request_repaint();
        }
    });
    (tx, result)
}
