//! The page and the status line.

use vrc_we_sdk::{Button, Flow, Node, Slider, Status, Tone};

use crate::protocol::Device;

/// The name of the icon with Intiface's logo.
pub(crate) const LOGO: &str = "intiface";

/// The state to show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum State {
    Connecting,
    /// Nothing answers. It keeps trying.
    NotRunning,
    /// Connected to Intiface, without a device.
    Waiting,
    /// Connected, with a device.
    Connected,
    /// Refused by Intiface. It waits for Reconnect.
    Refused,
}

pub(crate) struct Snapshot<'a> {
    pub state: State,
    pub devices: &'a [Device],
    pub scanning: bool,
    /// Strongest allowed. `None` until it is loaded.
    pub limit: Option<f64>,
    pub running: bool,
    pub error: Option<&'a str>,
}

/// The line in the status bar.
pub(crate) fn bar(state: State) -> Status {
    line(state).icon(LOGO)
}

/// The line at the top of the page.
fn line(state: State) -> Status {
    match state {
        State::Connecting => Status::new(Tone::Waiting, "Connecting"),
        State::NotRunning => Status::new(Tone::Idle, "Not running"),
        State::Waiting => Status::new(Tone::Waiting, "Waiting for a device"),
        State::Connected => Status::new(Tone::Good, "Connected"),
        State::Refused => Status::new(Tone::Bad, "Refused this client"),
    }
}

pub(crate) fn view(s: &Snapshot) -> Node {
    let mut rows: Vec<Node> = vec![line(s.state).into()];
    match s.state {
        State::NotRunning => {
            rows.push("Start Intiface Central and its server. It connects on its own.".into())
        }
        State::Waiting => rows.push("Turn on a device, or scan for one.".into()),
        _ => {}
    }
    rows.extend(s.devices.iter().map(|d| Node::from(d.name.as_str())));
    if let Some(limit) = s.limit {
        rows.push(Slider::new("limit", "Strongest allowed", (0.0, 1.0), Some(limit)).into());
    }
    if s.running {
        rows.push(Button::new("stop", "Stop all devices").into());
    }
    if matches!(s.state, State::Waiting | State::Connected) {
        let (id, label) = match s.scanning {
            true => ("scan_stop", "Stop scanning"),
            false => ("scan", "Scan for devices"),
        };
        rows.push(Button::new(id, label).into());
    }
    rows.push(Button::new("reconnect", "Reconnect").into());
    if let Some(error) = s.error {
        rows.push(format!("Last error: {error}").into());
    }
    Flow::col(rows).into()
}
