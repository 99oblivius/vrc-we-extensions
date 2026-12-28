//! The page and the status line.

use vrc_we_sdk::{Button, Flow, Node, Status, Tone};

use crate::protocol::{Fact, Group};
use crate::Login;

/// The name of the icon with Twitch's logo.
pub(crate) const LOGO: &str = "twitch";

/// Whether events are being received.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Events {
    /// Nothing uses Twitch, so there is no connection.
    Idle,
    Connecting,
    /// Connected, but Twitch hasn't confirmed every subscription.
    Waiting,
    /// Connected, with every subscription confirmed.
    Connected,
}

/// What the page shows.
pub(crate) struct Snapshot<'a> {
    pub login: Login,
    pub events: Events,
    /// The account.
    pub who: Option<&'a str>,
    /// Twitch's link to approve the sign-in, while it is waiting for that.
    pub approve_at: Option<&'a str>,
    /// A sign-in has been started.
    pub signing: bool,
    /// The groups Twitch has confirmed.
    pub listening: Vec<Group>,
    /// The groups Twitch refused, and why.
    pub refused: Vec<(Group, &'a str)>,
    /// How many of the wanted subscriptions are confirmed.
    pub active: usize,
    pub total: usize,
    /// Twitch was busy. It will ask again after a wait.
    pub busy: bool,
    /// It will connect again after a wait.
    pub resting: bool,
    /// The groups the sign-in doesn't allow, and the permission each needs.
    pub missing: &'a [(Group, &'static str)],
    pub last: Option<&'a Fact>,
    pub error: Option<&'a str>,
}

/// The line about the sign-in.
fn login_line(s: &Snapshot) -> Status {
    match s.login {
        Login::In => Status::new(
            Tone::Good,
            format!("Signed in as {}", s.who.unwrap_or_default()),
        ),
        _ if s.signing => Status::new(Tone::Waiting, "Waiting for your approval"),
        Login::Checking => Status::new(Tone::Waiting, "Checking the sign-in"),
        Login::Out => Status::new(Tone::Idle, "Not signed in"),
        Login::Expired => Status::new(Tone::Bad, "Sign-in expired"),
    }
}

/// The line about the events.
fn events_line(events: Events) -> Status {
    match events {
        Events::Idle => Status::new(Tone::Idle, "Nothing to listen for"),
        Events::Connecting => Status::new(Tone::Waiting, "Connecting"),
        Events::Waiting => Status::new(Tone::Waiting, "Waiting"),
        Events::Connected => Status::new(Tone::Good, "Connected"),
    }
}

/// The line in the status bar: about the sign-in until there is one, then about
/// the events.
pub(crate) fn bar(s: &Snapshot) -> Status {
    let line = match (s.login, s.events) {
        (Login::In, Events::Idle) => Status::new(Tone::Idle, "Signed in"),
        (Login::In, events) => events_line(events),
        _ => login_line(s),
    };
    line.icon(LOGO)
}

/// The page.
pub(crate) fn view(s: &Snapshot) -> Node {
    let mut rows: Vec<Node> = vec![login_line(s).into()];
    if s.login == Login::In {
        rows.push(events_line(s.events).into());
        rows.extend(detail(s).into_iter().map(Node::from));
    }
    if let Some(link) = s.approve_at {
        rows.push(
            "Approve this client in your browser. You don't have to type anything here.".into(),
        );
        rows.push(Button::link("Open the approval page", link).into());
        rows.push(Button::new("cancel", "Cancel").into());
    } else {
        rows.extend(actions(s));
    }
    if let Some(fact) = s.last {
        rows.push(Node::Divider);
        let mut last = format!("Last: {} by {}", fact.kind, fact.user);
        if !fact.message.is_empty() {
            last += &format!(": {}", fact.message);
        }
        rows.push(last.into());
    }
    if let Some(error) = s.error {
        rows.push(format!("Last error: {error}").into());
    }
    Flow::col(rows).into()
}

/// What to add to the line about the events.
fn detail(s: &Snapshot) -> Vec<String> {
    let mut rows = Vec::new();
    match s.events {
        Events::Idle => rows.push("None of your mappings or scripts use Twitch yet.".to_owned()),
        Events::Connecting if s.resting => rows.push("Trying again shortly.".to_owned()),
        Events::Connecting => {}
        Events::Waiting | Events::Connected => {
            if !s.listening.is_empty() {
                rows.push(format!("Listening for {}", labels(&s.listening)));
            }
            if s.events == Events::Waiting && s.active + s.refused.len() < s.total {
                rows.push(format!("Subscribing, {} of {}.", s.active, s.total));
            }
        }
    }
    if s.busy {
        rows.push("Busy, trying again.".to_owned());
    }
    if !s.missing.is_empty() {
        rows.push(format!(
            "Not listening, because these need more access: {}",
            s.missing
                .iter()
                .map(|(group, scope)| format!("{} ({scope})", label_of(*group)))
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    for (group, why) in &s.refused {
        rows.push(format!("{} refused: {why}", label_of(*group)));
    }
    rows
}

/// The buttons. Reconnect and Forget are also there when a saved sign-in can't
/// be used, since the keyring may just be locked.
fn actions(s: &Snapshot) -> Vec<Node> {
    let mut rows = Vec::new();
    let held = s.who.is_some();
    match s.login {
        Login::In => {
            if !s.missing.is_empty() {
                rows.push(Button::new("connect", "Grant access").into());
            }
            rows.push(Button::new("reconnect", "Reconnect").into());
            rows.push(Button::new("forget", "Forget the token").into());
        }
        Login::Checking => {}
        Login::Out | Login::Expired if s.signing => {}
        Login::Out | Login::Expired => {
            rows.push(
                "You approve this client once in your browser, and never type a password here."
                    .into(),
            );
            rows.push(Button::new("connect", "Connect").into());
            if held {
                rows.push(Button::new("reconnect", "Reconnect").into());
                rows.push(Button::new("forget", "Forget the token").into());
            }
        }
    }
    rows
}

fn labels(groups: &[Group]) -> String {
    groups
        .iter()
        .map(|g| label_of(*g))
        .collect::<Vec<_>>()
        .join(", ")
}

/// The name of a group on the page.
fn label_of(group: Group) -> &'static str {
    match group {
        Group::Redeems => "Channel point redemptions",
        Group::Chat => "Chat messages",
        Group::Subs => "Subscriptions and gifts",
        Group::Cheer => "Cheers",
        Group::Raid => "Raids",
        Group::Hype => "Hype train",
        Group::Follow => "Follows",
        Group::Live => "Going live and offline",
        Group::Poll => "Polls",
    }
}
