//! `@INTIFACE`: vibrates devices through a local Intiface server.
//!
//! One task keeps the connection (`linked`), and each running call has its
//! own (`vibrate`).
//!
//! The protocol has no duration: a device runs until something stops it. Each
//! call stops its outputs when it ends for any reason (`Holding`). If the
//! extension or the client stops or crashes, the connection closes and the
//! server stops every device. A client that freezes with the connection open is
//! only caught by the server's ping limit, which is off by default.

mod manifest;
mod page;
mod protocol;

use std::rc::Rc;
use std::time::Duration;

use vrc_we_sdk::tasks::{race, App, Conn, Cx, Either, Task, Tasks};
use vrc_we_sdk::{Endpoint, Event, Manifest, UiEvent, Value};

use page::{Snapshot, State};
use protocol::{Device, Message};

vrc_we_sdk::export!(Tasks<Intiface>);

const PAGE: &str = "intiface";
const K_LIMIT: &str = "limit";

/// The longest one call can run, in seconds.
const SECONDS_MAX: f64 = 300.0;
/// How many calls can run at the same time.
const DRIVES_MAX: usize = 16;
/// The shortest wait before trying to connect again. It doubles each time, up
/// to [`RETRY_MAX`].
const RETRY: Duration = Duration::from_secs(5);
const RETRY_MAX: Duration = Duration::from_secs(60);
/// How long the server has to answer after the socket opens.
const GREETING: Duration = Duration::from_secs(5);

/// The state of the connection.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Link {
    /// Connecting, or waiting for the server's first answer.
    #[default]
    Asking,
    /// Waiting to try again.
    Resting,
    Ready,
    /// Intiface refused this client. Trying again wouldn't help, so it waits
    /// for Reconnect.
    Refused,
}

/// How a session with the server ended.
enum End {
    Lost(Option<String>),
    Refused(String),
}

/// One output of a device.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Target {
    device: u32,
    feature: u32,
}

/// The outputs a running call is driving. An output belongs to one call at a
/// time. A call that has lost all of its outputs has been stopped or taken
/// over.
#[derive(Debug, Clone, PartialEq)]
struct Drive {
    call: u64,
    targets: Vec<Target>,
    level: f64,
}

#[derive(Default)]
pub struct Intiface {
    link: Link,
    /// The task that keeps the connection. Replacing it reconnects.
    linked: Option<Task>,
    /// The connection, once the server has answered.
    server: Option<Rc<Conn>>,
    /// Whether the server has answered since the last Reconnect.
    answered: bool,
    devices: Vec<Device>,
    drives: Vec<Drive>,
    /// Strongest allowed. `None` until it is loaded, and nothing runs before
    /// that.
    limit: Option<f64>,
    scanning: bool,
    next_id: u64,
    error: Option<String>,
}

/// Keeps connecting to the server for as long as the extension runs.
async fn linked(cx: Cx<Intiface>) {
    let mut wait = RETRY;
    loop {
        cx.with(|s| s.link = Link::Asking);
        let end = session(&cx, &mut wait).await;
        if !cx.with(|s| s.ended(&cx, end)) {
            return;
        }
        cx.sleep(wait).await;
        wait = (wait * 2).min(RETRY_MAX);
    }
}

/// One connection, from opening to closing. Resets `wait` once the server
/// answers.
async fn session(cx: &Cx<Intiface>, wait: &mut Duration) -> End {
    let server = match cx.open(Endpoint::ws(protocol::URL)).await {
        Ok(server) => Rc::new(server),
        Err(error) => return End::Lost(Some(error.to_string())),
    };
    server.send(protocol::request_server_info(cx.with(Intiface::id)));
    let (max_ping_ms, rest) = match cx.timeout(GREETING, greeting(cx, &server)).await {
        Ok(Ok(greeted)) => greeted,
        Ok(Err(end)) => return end,
        Err(_) => return End::Lost(None),
    };
    *wait = RETRY;
    cx.with(|s| {
        s.greeted(Rc::clone(&server));
        cx.log("Connected");
        rest.into_iter().for_each(|m| s.message(cx, m));
    });
    let _pings = cx.spawn(|cx| pings(cx, max_ping_ms));
    loop {
        match frame(cx, &server).await {
            Ok(messages) => cx.with(|s| messages.into_iter().for_each(|m| s.message(cx, m))),
            Err(end) => return end,
        }
    }
}

/// Introduces the client to the server. Returns the server's ping limit and any
/// messages that came with its answer.
async fn greeting(cx: &Cx<Intiface>, server: &Conn) -> Result<(u32, Vec<Message>), End> {
    loop {
        let mut messages = frame(cx, server).await?.into_iter();
        while let Some(message) = messages.next() {
            match message {
                Message::ServerInfo { max_ping_ms } => {
                    return Ok((max_ping_ms, messages.collect()));
                }
                // Usually the server is older than version 4 of the protocol.
                Message::Error(why) => return Err(End::Refused(why)),
                _ => {}
            }
        }
    }
}

/// Waits for the next messages.
async fn frame(cx: &Cx<Intiface>, server: &Conn) -> Result<Vec<Message>, End> {
    let text = match server.recv().await {
        Ok(data) => data.into_text(),
        Err(closed) => return Err(End::Lost(closed.error)),
    };
    Ok(protocol::parse(&text).unwrap_or_else(|e| {
        cx.with(|s| s.failed(cx, format!("bad frame: {e}")));
        Vec::new()
    }))
}

/// Pings the server, if it asks for that. It does so at a third of the limit,
/// so one late ping doesn't stop a device.
async fn pings(cx: Cx<Intiface>, max_ping_ms: u32) {
    if max_ping_ms == 0 {
        return;
    }
    let every = Duration::from_millis(u64::from(max_ping_ms)) / 3;
    loop {
        cx.sleep(every).await;
        cx.with(|s| {
            let ping = protocol::ping(s.id());
            s.send(ping);
        });
    }
}

/// Stops a call's outputs when dropped, however the call ends.
struct Holding {
    cx: Cx<Intiface>,
    call: u64,
}

impl Drop for Holding {
    fn drop(&mut self) {
        self.cx.with(|s| s.let_go(self.call));
    }
}

/// Runs `vibrate`. Returns true when its time is up, and false if it couldn't
/// run or was stopped or taken over.
async fn vibrate(cx: Cx<Intiface>, call: u64, args: Vec<Value>) -> Value {
    let number = |i: usize| args.get(i).and_then(Value::as_f64).unwrap_or_default();
    let (intensity, seconds) = (number(0), number(1));
    let device = args.get(2).and_then(Value::as_str);
    let device = device.filter(|name| !name.is_empty());
    if !cx.with(|s| s.can_drive(&cx, device)) {
        return Value::Bool(false);
    }
    if seconds <= 0.0 {
        return Value::Bool(true);
    }
    cx.with(|s| s.take(call, device, intensity));
    let _holding = Holding {
        cx: cx.clone(),
        call,
    };
    let time = cx.sleep(Duration::from_secs_f64(seconds));
    let taken = cx.until(|s| !s.drives.iter().any(|d| d.call == call));
    Value::Bool(race(time, taken).await == Either::First(()))
}

impl Intiface {
    /// Shows and logs a problem.
    fn failed(&mut self, cx: &Cx<Self>, why: String) {
        cx.log(&why);
        self.error = Some(why);
    }

    fn id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    fn send(&self, text: String) {
        if let Some(server) = &self.server {
            server.send(text);
        }
    }

    /// The state to show.
    fn state(&self) -> State {
        match self.link {
            Link::Refused => State::Refused,
            Link::Ready if self.devices.is_empty() => State::Waiting,
            Link::Ready => State::Connected,
            Link::Resting if !self.answered => State::NotRunning,
            Link::Asking | Link::Resting => State::Connecting,
        }
    }

    fn greeted(&mut self, server: Rc<Conn>) {
        self.server = Some(server);
        self.link = Link::Ready;
        self.answered = true;
        self.error = None;
        let devices = protocol::request_devices(self.id());
        self.send(devices);
    }

    /// Records how a session ended. Returns whether to connect again.
    fn ended(&mut self, cx: &Cx<Self>, end: End) -> bool {
        self.lost();
        match end {
            End::Lost(error) => {
                // If it never answered, it just isn't running. That isn't an
                // error.
                match error {
                    Some(why) if self.answered => self.failed(cx, why),
                    None if self.link == Link::Ready => cx.log("Disconnected"),
                    _ => {}
                }
                self.link = Link::Resting;
                true
            }
            End::Refused(why) => {
                self.failed(cx, why);
                self.link = Link::Refused;
                false
            }
        }
    }

    /// Ends every call. The server stops all devices when the connection
    /// closes.
    fn lost(&mut self) {
        self.server = None;
        self.devices.clear();
        self.drives.clear();
        self.scanning = false;
    }

    /// Connects again right away, even after a refusal.
    fn reconnect(&mut self, cx: &Cx<Self>) {
        self.lost();
        self.link = Link::Asking;
        self.answered = false;
        self.error = None;
        self.linked = Some(cx.spawn(linked));
    }

    /// Sets `targets` to `level`.
    fn hold(&mut self, targets: &[Target], level: f64) {
        for target in targets {
            let Some(output) = self
                .devices
                .iter()
                .find(|d| d.index == target.device)
                .and_then(|d| d.outputs.iter().find(|o| o.feature == target.feature))
            else {
                continue;
            };
            let value = output.value(level);
            let id = self.id();
            self.send(protocol::vibrate(id, target.device, target.feature, value));
        }
    }

    /// The outputs of the device with this name, or of all devices.
    fn targets(&self, device: Option<&str>) -> Vec<Target> {
        self.devices
            .iter()
            .filter(|d| device.is_none_or(|name| d.name == name))
            .flat_map(|d| {
                d.outputs.iter().map(|o| Target {
                    device: d.index,
                    feature: o.feature,
                })
            })
            .collect()
    }

    /// Whether a call for `device` can run now. Sets the error if not.
    fn can_drive(&mut self, cx: &Cx<Self>, device: Option<&str>) -> bool {
        if self.limit.is_none() || self.targets(device).is_empty() {
            return false;
        }
        let room = self.drives.len() < DRIVES_MAX;
        if !room {
            self.failed(cx, "Too many calls are vibrating devices already.".into());
        }
        room
    }

    /// Starts driving `device` for `call`, within the limit. Outputs are taken
    /// from the calls that had them.
    fn take(&mut self, call: u64, device: Option<&str>, intensity: f64) {
        let targets = self.targets(device);
        for drive in &mut self.drives {
            drive.targets.retain(|t| !targets.contains(t));
        }
        self.drives.retain(|d| !d.targets.is_empty());
        let level = intensity.min(self.limit.unwrap_or(0.0));
        self.hold(&targets, level);
        self.drives.push(Drive {
            call,
            targets,
            level,
        });
    }

    /// Stops the outputs that `call` still has.
    fn let_go(&mut self, call: u64) {
        if let Some(at) = self.drives.iter().position(|d| d.call == call) {
            let drive = self.drives.remove(at);
            self.hold(&drive.targets, 0.0);
        }
    }

    /// Stops every device, including what other programs started.
    fn stop(&mut self) {
        let stop = protocol::stop_all(self.id());
        self.send(stop);
        self.drives.clear();
    }

    /// Changes the limit, and lowers what is running if needed.
    fn set_limit(&mut self, cx: &Cx<Self>, limit: f64) {
        let limit = limit.clamp(0.0, 1.0);
        self.limit = Some(limit);
        cx.store(K_LIMIT, limit.to_string());
        for drive in self.drives.clone() {
            if drive.level > limit {
                self.hold(&drive.targets, limit);
            }
        }
        for drive in &mut self.drives {
            drive.level = drive.level.min(limit);
        }
    }

    /// Takes in the server's new list of devices. The server can give a
    /// device's old index to another device, so calls keep only outputs that
    /// haven't changed.
    fn devices_changed(&mut self, devices: Vec<Device>) {
        let kept = |t: &Target, old: &[Device], new: &[Device]| {
            let name = |list: &[Device]| {
                list.iter()
                    .find(|d| d.index == t.device)
                    .map(|d| d.name.clone())
            };
            name(old).is_some() && name(old) == name(new)
        };
        for drive in &mut self.drives {
            drive.targets.retain(|t| kept(t, &self.devices, &devices));
        }
        self.drives.retain(|d| !d.targets.is_empty());
        self.devices = devices;
    }

    fn message(&mut self, cx: &Cx<Self>, message: Message) {
        match message {
            Message::Devices(devices) => self.devices_changed(devices),
            Message::ScanningFinished => self.scanning = false,
            Message::Error(why) => self.failed(cx, why),
            Message::ServerInfo { .. } | Message::Other => {}
        }
    }

    fn scan(&mut self, on: bool) {
        let id = self.id();
        self.send(match on {
            true => protocol::start_scanning(id),
            false => protocol::stop_scanning(id),
        });
        self.scanning = on;
    }

    fn pressed(&mut self, cx: &Cx<Self>, button: &str) {
        match button {
            "stop" => self.stop(),
            "scan" => self.scan(true),
            "scan_stop" => self.scan(false),
            "reconnect" => self.reconnect(cx),
            _ => {}
        }
    }
}

impl App for Intiface {
    fn manifest() -> Manifest {
        manifest::build()
    }

    async fn start(cx: Cx<Self>) {
        cx.with(|s| s.linked = Some(cx.spawn(linked)));
        let stored = cx.load(K_LIMIT).await.and_then(|text| text.parse().ok());
        cx.with(|s| s.limit = Some(stored.unwrap_or(1.0_f64).clamp(0.0, 1.0)));
    }

    fn event(&mut self, cx: &Cx<Self>, event: Event) {
        match event {
            Event::Call {
                id, method, args, ..
            } => match method.as_str() {
                "vibrate" => cx.answer(id, |cx| vibrate(cx, id, args)),
                method => {
                    let stops = method == "stop";
                    if stops {
                        self.stop();
                    }
                    cx.reply(id, stops);
                }
            },
            Event::Ui { event, .. } => match event {
                UiEvent::Number { id, value } if id == "limit" => self.set_limit(cx, value),
                UiEvent::Pressed { id } => self.pressed(cx, &id),
                _ => {}
            },
            _ => {}
        }
    }

    fn publish(&self, cx: &Cx<Self>) {
        let state = self.state();
        let level = self.drives.iter().map(|d| d.level).fold(0.0, f64::max);
        cx.field("connected", state == State::Connected);
        cx.field("devices", self.devices.len() as f64);
        cx.field("level", level);
        let view = page::view(&Snapshot {
            state,
            devices: &self.devices,
            scanning: self.scanning,
            limit: self.limit,
            running: !self.drives.is_empty(),
            error: self.error.as_deref(),
        });
        cx.page(PAGE, view);
        cx.status(Some(page::bar(state)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vrc_we_sdk::{Command, Data, Extension, Tone};

    type Module = Tasks<Intiface>;

    fn sent(out: &[Command]) -> Vec<String> {
        out.iter()
            .filter_map(|c| match c {
                Command::Send {
                    data: Data::Text(text),
                    ..
                } => Some(text.clone()),
                _ => None,
            })
            .collect()
    }

    /// The values `out` sets outputs to, in order.
    fn values(out: &[Command]) -> Vec<i64> {
        sent(out)
            .iter()
            .filter_map(|text| {
                let frame: serde_json::Value = serde_json::from_str(text).ok()?;
                frame[0]["OutputCmd"]["Command"]["Vibrate"]["Value"].as_i64()
            })
            .collect()
    }

    fn replied(out: &[Command], call: u64) -> Option<bool> {
        out.iter().find_map(|c| match c {
            Command::Reply {
                id,
                value: Value::Bool(answer),
            } if *id == call => Some(*answer),
            _ => None,
        })
    }

    fn opened(out: &[Command]) -> Option<u64> {
        out.iter().find_map(|c| match c {
            Command::Open { id, .. } => Some(*id),
            _ => None,
        })
    }

    fn line(out: &[Command]) -> Option<(Tone, String)> {
        out.iter().rev().find_map(|c| match c {
            Command::Status(Some(s)) => Some((s.tone, s.label.clone())),
            _ => None,
        })
    }

    /// The id of the timer in `out` that runs for `wait`.
    fn timer(out: &[Command], wait: Duration) -> Option<String> {
        out.iter().find_map(|c| match c {
            Command::Timer { id, after_ms } if u128::from(*after_ms) == wait.as_millis() => {
                Some(id.clone())
            }
            _ => None,
        })
    }

    fn fire(t: &mut Module, name: &str) -> Vec<Command> {
        t.handle(Event::Timer {
            id: name.into(),
            at_ms: 0,
        })
    }

    fn text(socket: u64, body: &str) -> Event {
        Event::Received {
            id: socket,
            data: Data::Text(body.into()),
        }
    }

    fn device_list(devices: &[(u32, &str)]) -> String {
        let devices: serde_json::Map<String, serde_json::Value> = devices
            .iter()
            .map(|(index, name)| {
                (
                    index.to_string(),
                    serde_json::json!({
                        "DeviceIndex": index,
                        "DeviceName": name,
                        "DeviceMessageTimingGap": 100,
                        "DeviceFeatures": {
                            "0": {"FeatureIndex": 0, "FeatureDescription": "",
                                  "Output": {"Vibrate": {"Value": [0, 20]}}},
                        },
                    }),
                )
            })
            .collect();
        serde_json::json!([{"DeviceList": {"Id": 0, "Devices": devices}}]).to_string()
    }

    /// An extension that is connected and has these devices.
    fn connected(devices: &[(u32, &str)]) -> (Module, u64) {
        let mut t = Module::default();
        let out = t.handle(Event::Start);
        let socket = opened(&out).expect("it looks for the server right away");
        t.handle(Event::Loaded {
            key: K_LIMIT.into(),
            value: None,
        });
        let out = t.handle(Event::Opened {
            id: socket,
            answer: None,
            certificate: None,
        });
        assert!(sent(&out)[0].contains("\"ProtocolVersionMajor\":4"));
        t.handle(text(
            socket,
            r#"[{"ServerInfo":{"Id":1,"MaxPingTime":0,"ProtocolVersionMajor":4,"ProtocolVersionMinor":0,"ServerName":"x"}}]"#,
        ));
        t.handle(text(socket, &device_list(devices)));
        (t, socket)
    }

    fn vibrate(t: &mut Module, call: u64, intensity: f64, seconds: f64) -> Vec<Command> {
        t.handle(Event::Call {
            id: call,
            method: "vibrate".into(),
            args: vec![
                Value::Number(intensity),
                Value::Number(seconds),
                Value::None,
            ],
            from: None,
        })
    }

    #[test]
    fn its_manifest_is_one_the_client_accepts() {
        let manifest = Module::default().manifest();
        assert_eq!(manifest.validate(), Ok(()));
        // The script editor shows it on hover.
        let ns = manifest.namespace.expect("a namespace");
        let bare: Vec<&str> = ns
            .fields
            .iter()
            .map(|f| (&f.name, &f.summary))
            .chain(ns.methods.iter().map(|m| (&m.name, &m.summary)))
            .filter(|(_, summary)| summary.is_empty())
            .map(|(name, _)| name.as_str())
            .collect();
        assert!(bare.is_empty(), "no summary: {bare:?}");
    }

    /// The protocol has no duration, so the extension has to stop the device.
    #[test]
    fn a_drive_holds_for_its_time_then_stops_and_answers() {
        let (mut t, _) = connected(&[(0, "Hush")]);
        let out = vibrate(&mut t, 7, 0.5, 3.0);
        assert_eq!(values(&out), [10], "half of the device's twenty steps");
        let time = timer(&out, Duration::from_millis(3000)).expect("it has a length");
        assert_eq!(replied(&out, 7), None, "a coroutine answers when it ends");

        let out = fire(&mut t, &time);
        assert_eq!(values(&out), [0]);
        assert_eq!(replied(&out, 7), Some(true));
    }

    #[test]
    fn nothing_runs_before_the_limit_is_read_or_without_a_device() {
        let mut t = Module::default();
        let out = t.handle(Event::Start);
        let socket = opened(&out).unwrap();
        t.handle(Event::Opened {
            id: socket,
            answer: None,
            certificate: None,
        });
        t.handle(text(socket, r#"[{"ServerInfo":{"Id":1,"MaxPingTime":0}}]"#));
        t.handle(text(socket, &device_list(&[(0, "Hush")])));
        let out = vibrate(&mut t, 1, 1.0, 1.0);
        assert_eq!(values(&out), [0; 0], "the limit isn't known yet");
        assert_eq!(replied(&out, 1), Some(false));

        let (mut none, _) = connected(&[]);
        let out = vibrate(&mut none, 2, 1.0, 1.0);
        assert_eq!(replied(&out, 2), Some(false));
    }

    /// The limit applies to every caller, and lowering it applies to what is
    /// running.
    #[test]
    fn the_limit_applies_to_new_and_running_calls() {
        let (mut t, _) = connected(&[(0, "Hush")]);
        let out = t.handle(Event::Ui {
            page: PAGE.into(),
            event: UiEvent::Number {
                id: "limit".into(),
                value: 0.5,
            },
        });
        assert!(out.iter().any(|c| matches!(c, Command::Store { key, value }
            if key == K_LIMIT && value == "0.5")));
        let out = vibrate(&mut t, 1, 1.0, 10.0);
        assert_eq!(values(&out), [10], "full strength is lowered to the limit");
        let out = t.handle(Event::Ui {
            page: PAGE.into(),
            event: UiEvent::Number {
                id: "limit".into(),
                value: 0.25,
            },
        });
        assert_eq!(values(&out), [5], "a lower limit applies right away");
    }

    #[test]
    fn a_stored_limit_is_read_back() {
        let mut t = Module::default();
        t.handle(Event::Start);
        t.handle(Event::Loaded {
            key: K_LIMIT.into(),
            value: Some("0.3".into()),
        });
        assert_eq!(t.cx().with(|s| s.limit), Some(0.3));
    }

    #[test]
    fn a_cancelled_flow_stops_its_output_and_doesnt_answer() {
        let (mut t, _) = connected(&[(0, "Hush")]);
        let time = timer(
            &vibrate(&mut t, 7, 0.5, 30.0),
            Duration::from_millis(30_000),
        )
        .unwrap();
        let out = t.handle(Event::Cancel { id: 7 });
        assert_eq!(values(&out), [0]);
        assert_eq!(replied(&out, 7), None);
        assert!(out
            .iter()
            .any(|c| matches!(c, Command::CancelTimer { id } if *id == time)));
    }

    #[test]
    fn stop_stops_every_device_and_answers_every_call() {
        let (mut t, _) = connected(&[(0, "Hush"), (1, "Lush")]);
        let time = timer(
            &vibrate(&mut t, 1, 1.0, 30.0),
            Duration::from_millis(30_000),
        )
        .unwrap();
        let out = t.handle(Event::Call {
            id: 2,
            method: "stop".into(),
            args: Vec::new(),
            from: None,
        });
        assert!(sent(&out)[0].contains("StopCmd"));
        assert_eq!(replied(&out, 1), Some(false), "its time wasn't up");
        assert_eq!(replied(&out, 2), Some(true));
        assert_eq!(
            fire(&mut t, &time)
                .iter()
                .filter(|c| matches!(c, Command::Reply { .. }))
                .count(),
            0
        );
    }

    /// The timer of a call that was taken over doesn't stop the new one.
    #[test]
    fn the_last_call_takes_over_an_output() {
        let (mut t, _) = connected(&[(0, "Hush")]);
        let time = timer(
            &vibrate(&mut t, 1, 0.5, 30.0),
            Duration::from_millis(30_000),
        )
        .unwrap();
        let out = vibrate(&mut t, 2, 1.0, 30.0);
        assert_eq!(values(&out), [20]);
        assert_eq!(replied(&out, 1), Some(false));
        let out = fire(&mut t, &time);
        assert_eq!(
            values(&out),
            [0; 0],
            "the old timer doesn't stop the new call"
        );
    }

    #[test]
    fn a_named_device_is_the_only_one_driven() {
        let (mut t, _) = connected(&[(0, "Hush"), (1, "Lush")]);
        let out = t.handle(Event::Call {
            id: 1,
            method: "vibrate".into(),
            args: vec![
                Value::Number(1.0),
                Value::Number(1.0),
                Value::Text("Lush".into()),
            ],
            from: None,
        });
        assert_eq!(sent(&out).len(), 1);
        assert!(sent(&out)[0].contains("\"DeviceIndex\":1"));
        let out = t.handle(Event::Call {
            id: 2,
            method: "vibrate".into(),
            args: vec![
                Value::Number(1.0),
                Value::Number(1.0),
                Value::Text("Absent".into()),
            ],
            from: None,
        });
        assert_eq!(replied(&out, 2), Some(false));
    }

    /// The server stops every device when the connection closes, so calls end
    /// with it. The wait before connecting again grows.
    #[test]
    fn a_lost_socket_ends_every_drive_and_looks_again_with_a_growing_wait() {
        let (mut t, socket) = connected(&[(0, "Hush")]);
        vibrate(&mut t, 1, 1.0, 30.0);
        let out = t.handle(Event::Closed {
            id: socket,
            error: None,
            close: None,
        });
        assert_eq!(replied(&out, 1), Some(false));
        assert!(out.contains(&Command::Log {
            text: "Disconnected".into()
        }));
        let retry = timer(&out, RETRY).expect("it waits");
        assert_eq!(opened(&out), None);
        assert_eq!(
            line(&out),
            Some((Tone::Waiting, "Connecting".to_owned())),
            "it was connected before, so it connects again"
        );
        let out = fire(&mut t, &retry);
        let again = opened(&out).expect("it looks again");
        let out = t.handle(Event::Closed {
            id: again,
            error: Some("refused".into()),
            close: None,
        });
        assert!(timer(&out, RETRY * 2).is_some());
    }

    #[test]
    fn a_server_that_isnt_there_is_quiet_and_never_an_error() {
        let mut t = Module::default();
        let out = t.handle(Event::Start);
        let out = t.handle(Event::Closed {
            id: opened(&out).unwrap(),
            error: Some("connection refused".into()),
            close: None,
        });
        assert_eq!(line(&out), Some((Tone::Idle, "Not running".to_owned())));
        assert_eq!(t.cx().with(|s| s.error.clone()), None);
    }

    /// The server can reuse an index for another device.
    #[test]
    fn a_device_leaving_ends_its_drive_and_its_index_coming_back_isnt_driven() {
        let (mut t, socket) = connected(&[(0, "Hush"), (1, "Lush")]);
        vibrate(&mut t, 1, 1.0, 30.0);
        let out = t.handle(text(socket, &device_list(&[(1, "Lush")])));
        assert_eq!(replied(&out, 1), None, "it still has the other device");
        let out = t.handle(text(socket, &device_list(&[(0, "Edge"), (1, "Other")])));
        assert_eq!(
            replied(&out, 1),
            Some(false),
            "neither device is the one it had"
        );
        assert_eq!(t.cx().with(|s| s.drives.len()), 0);
    }

    #[test]
    fn it_pings_inside_a_servers_limit_and_not_when_it_has_none() {
        let mut t = Module::default();
        let out = t.handle(Event::Start);
        let socket = opened(&out).unwrap();
        t.handle(Event::Opened {
            id: socket,
            answer: None,
            certificate: None,
        });
        let out = t.handle(text(
            socket,
            r#"[{"ServerInfo":{"Id":1,"MaxPingTime":3000}}]"#,
        ));
        let ping = timer(&out, Duration::from_millis(1000)).expect("a third of the limit");
        let out = fire(&mut t, &ping);
        assert!(sent(&out)[0].contains("Ping"));
        assert!(timer(&out, Duration::from_millis(1000)).is_some());

        let mut t = Module::default();
        let out = t.handle(Event::Start);
        let socket = opened(&out).unwrap();
        t.handle(Event::Opened {
            id: socket,
            answer: None,
            certificate: None,
        });
        let out = t.handle(text(socket, r#"[{"ServerInfo":{"Id":1,"MaxPingTime":0}}]"#));
        let waits = |c: &Command| matches!(c, Command::Timer { .. });
        assert!(!out.iter().any(waits), "no limit, no ping");
    }

    /// Trying again would get the same answer.
    #[test]
    fn a_refused_greeting_holds_until_reconnect_and_never_loops() {
        let mut t = Module::default();
        let out = t.handle(Event::Start);
        let socket = opened(&out).unwrap();
        t.handle(Event::Opened {
            id: socket,
            answer: None,
            certificate: None,
        });
        let out = t.handle(text(
            socket,
            r#"[{"Error":{"Id":1,"ErrorCode":1,"ErrorMessage":"Spec too new"}}]"#,
        ));
        assert_eq!(
            line(&out),
            Some((Tone::Bad, "Refused this client".to_owned()))
        );
        let logged = Command::Log {
            text: "Spec too new".into(),
        };
        assert!(out.contains(&logged));
        let asks = |c: &Command| matches!(c, Command::Timer { .. } | Command::Open { .. });
        assert!(!out.iter().any(asks), "it doesn't connect again");
        let out = t.handle(Event::Ui {
            page: PAGE.into(),
            event: UiEvent::Pressed {
                id: "reconnect".into(),
            },
        });
        assert!(opened(&out).is_some(), "the user asked again");
    }

    #[test]
    fn a_server_that_never_greets_is_closed_and_looked_for_again() {
        let mut t = Module::default();
        let out = t.handle(Event::Start);
        let socket = opened(&out).unwrap();
        let out = t.handle(Event::Opened {
            id: socket,
            answer: None,
            certificate: None,
        });
        let greeting = timer(&out, GREETING).expect("it waits so long");
        let out = fire(&mut t, &greeting);
        assert!(out
            .iter()
            .any(|c| matches!(c, Command::Close { id } if *id == socket)));
        assert!(timer(&out, RETRY).is_some());
    }

    #[test]
    fn a_frame_from_another_socket_changes_nothing() {
        let (mut t, socket) = connected(&[(0, "Hush")]);
        t.handle(text(socket + 99, &device_list(&[])));
        assert_eq!(t.cx().with(|s| s.devices.len()), 1);
    }

    #[test]
    fn connected_needs_a_device_and_says_so() {
        let (mut t, socket) = connected(&[]);
        assert_eq!(t.cx().with(|s| s.state()), State::Waiting);
        let out = t.handle(text(socket, &device_list(&[(0, "Hush")])));
        assert_eq!(line(&out), Some((Tone::Good, "Connected".to_owned())));
        assert!(out
            .iter()
            .any(|c| matches!(c, Command::Field { name, value }
            if name == "connected" && *value == Value::Bool(true))));
    }
}
