//! `@TWITCH`: reacts to events on a Twitch channel, and sends messages, polls
//! and more.
//!
//! Each job is a task:
//!
//! - `sign_in` gets a token through Twitch's device code flow, which needs no
//!   secret and no redirect.
//! - `check` checks the token in the keyring at the start.
//! - `keep_token` renews it a minute before it expires, or when a request
//!   gets a 401. A refresh token works once and expires after 30 days.
//! - `listen` keeps the EventSub connection, and `subscribe` requests the
//!   subscriptions that mappings and scripts need.
//! - `act` sends one action.

mod manifest;
mod page;
mod protocol;

use std::collections::{BTreeMap, VecDeque};
use std::time::Duration;

use vrc_we_sdk::tasks::{race, App, Conn, Cx, Either, HttpRequest, Task, Tasks};
use vrc_we_sdk::{Data, Endpoint, Event, Header, Manifest, Shape, UiEvent, Value};

use page::{Events, Snapshot};
use protocol::{
    Frame, Group, Identity, Token, CHAT_MAX, CHOICE_MAX, GROUPS, POLL_TITLE_MAX, TITLE_MAX,
};
use serde_json::Value as Json;

vrc_we_sdk::export!(Tasks<Twitch>);

const PAGE: &str = "twitch";
/// Contains `Bearer <token>`, the header Twitch expects.
const SECRET_AUTH: &str = "auth";
const SECRET_REFRESH: &str = "refresh";
const K_IDENTITY: &str = "identity";

/// The permission each action needs.
const SCOPE_CHAT: &str = "user:write:chat";
const SCOPE_CLIP: &str = "clips:edit";
const SCOPE_BROADCAST: &str = "channel:manage:broadcast";
const SCOPE_ANNOUNCE: &str = "moderator:manage:announcements";
const SCOPE_COMMERCIAL: &str = "channel:edit:commercial";
const SCOPE_POLLS: &str = "channel:manage:polls";

/// The id of this application on Twitch. It is public. A fork needs its own.
const CLIENT_ID: &str = "awyzerbycsfre9z9rsox3q0wlpnn9r";

/// How long before a token expires it is renewed.
const REFRESH_LEAD: Duration = Duration::from_secs(60);
/// The shortest wait before asking Twitch again. It doubles each time, up to
/// [`RETRY_MAX`].
const RETRY: Duration = Duration::from_secs(5);
const RETRY_MAX: Duration = Duration::from_secs(300);
/// How long Twitch has to welcome a new connection.
const WELCOME: Duration = Duration::from_secs(30);
/// How many subscriptions are requested at the same time.
const SUB_WINDOW: usize = 4;
/// How many events are remembered, to ignore one that is sent twice.
const SEEN_MAX: usize = 64;
/// How many sent chat messages are remembered, to ignore them when they arrive
/// as events.
const OWN_CHAT_MAX: usize = 16;
/// How long a poll lasts if the caller doesn't say.
const POLL_SECONDS: f64 = 300.0;

/// The fields and signals that mappings and scripts use.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
struct Watched {
    fields: Vec<String>,
    signals: Vec<String>,
}

impl Group {
    /// The type of `signal`'s value.
    fn payload_shape(self, signal: &str) -> Shape {
        match (self, signal) {
            (Self::Redeems, _) => Shape::Text { max: 256 },
            (Self::Chat, _) => Shape::Text {
                max: vrc_we_sdk::TEXT_MAX,
            },
            (Self::Poll, "polled" | "poll_ended") => Shape::Text { max: 256 },
            (Self::Follow, _) | (Self::Live, _) => Shape::None,
            _ => Shape::Number(None),
        }
    }
}

/// The signal for an event, and its value.
fn signal_of(fact: &protocol::Fact) -> Option<(&'static str, Value)> {
    let kind = fact.kind.as_str();
    Some(match kind {
        "channel.channel_points_custom_reward_redemption.add" => {
            ("redeemed", Value::Text(fact.reward.clone()))
        }
        "channel.chat.message" => ("chatted", Value::Text(fact.message.clone())),
        "channel.subscribe" | "channel.subscription.message" => {
            ("subscribed", Value::Number(fact.tier))
        }
        "channel.subscription.gift" => ("gifted", Value::Number(fact.gifts)),
        "channel.cheer" => ("cheered", Value::Number(fact.bits)),
        "channel.raid" => ("raided", Value::Number(fact.viewers)),
        "channel.follow" => ("followed", Value::None),
        "channel.hype_train.begin" | "channel.hype_train.progress" | "channel.hype_train.end" => {
            ("hype", Value::Number(fact.level))
        }
        "stream.online" => ("went_live", Value::None),
        "stream.offline" => ("went_offline", Value::None),
        "channel.poll.begin" | "channel.poll.progress" => {
            ("polled", Value::Text(fact.title.clone()))
        }
        "channel.poll.end" => ("poll_ended", Value::Text(fact.winner.clone())),
        _ => return None,
    })
}

impl Watched {
    /// The groups these fields and signals need.
    fn groups(&self) -> Vec<Group> {
        let mut out: Vec<Group> = Vec::new();
        let want = |g: Group, out: &mut Vec<Group>| {
            if !out.contains(&g) {
                out.push(g);
            }
        };
        for signal in &self.signals {
            if let Some(g) = GROUPS
                .into_iter()
                .find(|g| g.signals().contains(&signal.as_str()))
            {
                want(g, &mut out);
            }
        }
        for field in &self.fields {
            match field.as_str() {
                // Every event sets these.
                "event" | "user_name" => {
                    for g in GROUPS {
                        want(g, &mut out);
                    }
                }
                "message" => {
                    want(Group::Chat, &mut out);
                    want(Group::Cheer, &mut out);
                    want(Group::Subs, &mut out);
                }
                "reward" | "input" => want(Group::Redeems, &mut out),
                "bits" => {
                    want(Group::Chat, &mut out);
                    want(Group::Cheer, &mut out);
                    want(Group::Hype, &mut out);
                }
                "tier" | "months" => want(Group::Subs, &mut out),
                "viewers" => want(Group::Raid, &mut out),
                "hype_level" | "hype_progress" | "hype_goal" => want(Group::Hype, &mut out),
                // `connected` needs a connection, which needs a subscription.
                // This group needs no permission.
                "live" | "connected" => want(Group::Live, &mut out),
                "poll_title" | "poll_status" | "poll_winner" | "poll_votes" => {
                    want(Group::Poll, &mut out)
                }
                // `user` and `error` don't come from events.
                _ => {}
            }
        }
        out.sort_by_key(|g| GROUPS.iter().position(|x| x == g));
        out
    }
}

/// The state of the sign-in.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Login {
    /// There is no token, or it couldn't be read from the keyring.
    #[default]
    Out,
    /// A token is being loaded or checked.
    Checking,
    /// The token is valid.
    In,
    /// Twitch refused the token, and refused to renew it.
    Expired,
}

/// A subscription that is needed.
#[derive(Debug, Clone, PartialEq)]
struct Wanted {
    group: Group,
    kind: &'static str,
    version: u32,
    condition: Json,
}

/// The state of a subscription. One that is needed and not listed hasn't been
/// requested yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Sub {
    /// Requested.
    Sent,
    /// Confirmed.
    Active,
    /// Twitch was busy or couldn't be reached. It will be requested again after
    /// a wait.
    Retrying,
    /// Refused. It isn't requested again until Reconnect or a new token.
    Refused(String),
}

/// A connection that Twitch has welcomed.
struct Socket {
    conn: Conn,
    session: String,
    /// If nothing arrives for this long, the connection is dead.
    quiet: Duration,
}

/// What can be sent to Twitch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Action {
    Chat,
    Clip,
    Marker,
    Announce,
    Title,
    Commercial,
    Poll,
}

impl Action {
    /// Its name in error messages, and the permission it needs.
    fn names(self) -> (&'static str, &'static str) {
        match self {
            Self::Chat => ("chat", SCOPE_CHAT),
            Self::Clip => ("clip", SCOPE_CLIP),
            Self::Marker => ("marker", SCOPE_BROADCAST),
            Self::Announce => ("announcement", SCOPE_ANNOUNCE),
            Self::Title => ("title", SCOPE_BROADCAST),
            Self::Commercial => ("commercial", SCOPE_COMMERCIAL),
            Self::Poll => ("poll", SCOPE_POLLS),
        }
    }
}

/// A chat message that was sent: its text, and its id once Twitch answered or
/// it arrived as an event, whichever is first. The second of the two removes
/// it. The event is ignored, so a reply doesn't trigger itself.
#[derive(Debug, Clone, PartialEq)]
struct OwnChat {
    text: String,
    id: Option<String>,
}

#[derive(Default)]
pub struct Twitch {
    login: Login,
    /// The account. It is kept until Forget, even if the keyring can't be read.
    identity: Option<Identity>,
    /// The task of a sign-in.
    signing: Option<Task>,
    /// The link to approve it.
    approve_at: Option<String>,
    /// The task that checks the token.
    checking: Option<Task>,
    /// The task that renews the token when it is due.
    renewal: Option<Task>,
    /// The token is being renewed, so requests have to wait.
    renewing: bool,
    /// How often the token was renewed. A request that got a 401 waits for this
    /// to change.
    renewals: u64,

    watched: Watched,
    /// The subscriptions that are needed and allowed.
    wanted: Vec<Wanted>,
    /// The groups the sign-in doesn't allow, and the permission each needs.
    missing: Vec<(Group, &'static str)>,
    /// The task that keeps the connection.
    listening: Option<Task>,
    /// The id of the EventSub session.
    session: Option<String>,
    /// The subscriptions of this session, by type. They are kept even when
    /// nothing needs them, since what is needed changes with every avatar.
    subs: BTreeMap<String, Sub>,
    /// It will connect again after a wait.
    resting: bool,
    /// The next wait. Zero stands for the shortest.
    backoff: Duration,

    /// The tasks sending actions.
    actions: Vec<Task>,
    own_chat: VecDeque<OwnChat>,
    stream_live: bool,
    /// The ids of the latest events. Twitch can send one twice, for example on
    /// both connections while it moves them.
    seen: VecDeque<String>,
    last: Option<protocol::Fact>,
    error: Option<String>,
}

/// Sends a request and returns the status and the JSON.
async fn ask(cx: &Cx<Twitch>, request: HttpRequest) -> Result<(u16, Json), String> {
    let answer = cx.http(request).await.map_err(|e| e.to_string())?;
    let body = serde_json::from_str(&answer.body.into_text()).unwrap_or(Json::Null);
    Ok((answer.status, body))
}

/// Twitch's reason for refusing a request, or `what` with the status.
fn why(body: &Json, what: &str, status: u16) -> String {
    protocol::parse_error(body).unwrap_or_else(|| format!("{what} ({status})"))
}

/// A form request without a token.
fn form(url: &str, body: String) -> HttpRequest {
    HttpRequest::post(url).body("application/x-www-form-urlencoded", body)
}

fn authorized(request: HttpRequest) -> HttpRequest {
    request.header("Authorization", Header::Secret(SECRET_AUTH.to_owned()))
}

fn ms(ms: u32) -> Duration {
    Duration::from_millis(ms.into())
}

/// The wait after `wait`.
fn longer(wait: Duration) -> Duration {
    (wait * 2).min(RETRY_MAX)
}

/// When to renew a token that lasts `life_ms`.
fn renewal_in(life_ms: u64) -> Duration {
    let wait = Duration::from_millis(life_ms).saturating_sub(REFRESH_LEAD);
    wait.max(Duration::from_secs(1))
}

/// Gets a link from Twitch, shows it, and waits for the approval.
async fn sign_in(cx: Cx<Twitch>) {
    let body = protocol::device_body(CLIENT_ID, &Twitch::scopes());
    let device = match ask(&cx, form(protocol::DEVICE_URL, body)).await {
        Ok((200, body)) => protocol::parse_device(&body),
        Ok((status, body)) => Err(why(&body, "The sign-in was refused", status)),
        Err(why) => Err(why),
    };
    let token = match device {
        Ok(device) => {
            cx.with(|s| {
                s.approve_at = Some(device.link.clone());
                s.error = None;
            });
            cx.timeout(ms(device.expires_ms), approval(&cx, &device))
                .await
                .unwrap_or_else(|_| Err("The sign-in expired: connect again.".to_owned()))
        }
        Err(why) => Err(why),
    };
    cx.with(|s| {
        s.cancel_sign_in();
        match token {
            Ok(token) => s.signed_in(&cx, &token),
            Err(why) => s.failed(&cx, why),
        }
    });
}

/// Asks Twitch every few seconds until `device` is approved, refused or
/// expired.
async fn approval(cx: &Cx<Twitch>, device: &protocol::DeviceCode) -> Result<Token, String> {
    let mut pace = ms(device.interval_ms);
    loop {
        cx.sleep(pace).await;
        let body = protocol::device_token_body(CLIENT_ID, &Twitch::scopes(), &device.code);
        let (status, body) = match ask(cx, form(protocol::TOKEN_URL, body)).await {
            Ok(answer) => answer,
            Err(why) => {
                cx.with(|s| s.failed(cx, why));
                continue;
            }
        };
        if status == 200 {
            return protocol::parse_token(&body);
        }
        let said = body.get("message").and_then(Json::as_str);
        let said = said.unwrap_or_default().to_lowercase();
        if status == 400 && said.contains("slow_down") {
            pace += Duration::from_secs(5);
        } else if status != 400 || !said.contains("authorization_pending") {
            return Err(why(&body, "The sign-in was refused", status));
        }
    }
}

/// Checks the token in the keyring, if there is one.
async fn check(cx: Cx<Twitch>) {
    // A renewal that is running replaces the token.
    let before = cx.with(|s| s.renewals);
    cx.until(|s| !s.renewing).await;
    // The keyring may just be locked, so the account is kept.
    if cx.with(|s| s.renewals) == before && cx.load_secret(SECRET_AUTH).await.is_none() {
        cx.with(|s| s.login = Login::Out);
        return;
    }
    identify(cx).await;
}

/// Asks Twitch what the token is for, until it answers.
async fn identify(cx: Cx<Twitch>) {
    let (mut wait, mut renewed) = (RETRY, false);
    loop {
        let used = cx.with(|s| s.renewals);
        // The one call that needs no client id.
        let validate = authorized(HttpRequest::get(protocol::VALIDATE_URL));
        let unknown = match ask(&cx, validate).await {
            Ok((200, body)) => match protocol::parse_validate(&body) {
                Ok(identity) => return cx.with(|s| s.checked(&cx, identity)),
                Err(why) => why,
            },
            Ok((401, _)) if !renewed => {
                newer_token(&cx, used).await;
                renewed = true;
                continue;
            }
            Ok((status, body)) => why(&body, "the check failed", status),
            Err(why) => why,
        };
        cx.with(|s| s.failed(&cx, unknown));
        cx.sleep(wait).await;
        wait = longer(wait);
    }
}

/// Waits until the token has been renewed more than `used` times. Signing out
/// cancels whoever waits here.
async fn newer_token(cx: &Cx<Twitch>, used: u64) {
    cx.with(|s| {
        if s.renewals == used {
            s.renew(cx);
        }
    });
    cx.until(|s| s.renewals > used).await;
}

/// The result of renewing a token.
enum Renewal {
    New(Token),
    /// Twitch couldn't be reached, so the token may still be good.
    Unknown(String),
    Over(Login, String),
}

/// Renews the token after `wait`, and then each time it is about to expire.
async fn keep_token(cx: Cx<Twitch>, mut wait: Duration) {
    loop {
        if !wait.is_zero() {
            cx.sleep(wait).await;
        }
        cx.with(|s| s.renewing = true);
        let renewal = renewal(&cx).await;
        let next = cx.with(|s| match renewal {
            Renewal::New(token) => {
                s.renewed(&cx, &token);
                Some(renewal_in(token.expires_ms))
            }
            Renewal::Unknown(why) => {
                s.renewing = false;
                s.failed(&cx, why);
                Some(RETRY_MAX)
            }
            Renewal::Over(login, why) => {
                s.signed_out(&cx, login, why);
                None
            }
        });
        match next {
            Some(next) => wait = next,
            None => return,
        }
    }
}

async fn renewal(cx: &Cx<Twitch>) -> Renewal {
    // The keyring may just be locked.
    let Some(refresh) = cx.load_secret(SECRET_REFRESH).await else {
        let why = "The refresh token couldn't be read: press Reconnect.";
        return Renewal::Over(Login::Out, why.to_owned());
    };
    let client = cx.with(|s| s.identity.as_ref().map(|i| i.client_id.clone()));
    let Some(client) = client else {
        let why = "The token was refused: connect again.";
        return Renewal::Over(Login::Expired, why.to_owned());
    };
    let body = protocol::refresh_body(&client, &refresh);
    match ask(cx, form(protocol::TOKEN_URL, body)).await {
        Ok((200, body)) => match protocol::parse_token(&body) {
            Ok(token) => Renewal::New(token),
            Err(why) => Renewal::Unknown(why),
        },
        // The refresh token was used already or has expired.
        Ok((status @ (400 | 401), body)) => Renewal::Over(
            Login::Expired,
            why(&body, "the renewal was refused", status),
        ),
        Ok((status, _)) => Renewal::Unknown(format!("the renewal failed ({status})")),
        Err(why) => Renewal::Unknown(why),
    }
}

/// Keeps a connection open while there is something to subscribe to. Twitch
/// closes one without subscriptions after ten seconds.
async fn listen(cx: Cx<Twitch>) {
    loop {
        cx.until(Twitch::usable).await;
        let lost = session(&cx).await;
        let wait = cx.with(|s| {
            // The subscriptions ended with the connection. Those that were
            // refused stay refused.
            s.subs.retain(|_, sub| matches!(sub, Sub::Refused(_)));
            s.session = None;
            s.resting = true;
            match lost {
                Some(why) => s.failed(&cx, why),
                None => cx.log("Disconnected"),
            }
            let wait = s.backoff.max(RETRY);
            s.backoff = longer(wait);
            wait
        });
        cx.sleep(wait).await;
        cx.with(|s| s.resting = false);
    }
}

/// One EventSub session, which can move to a new connection. Returns why it
/// ended, if known.
async fn session(cx: &Cx<Twitch>) -> Option<String> {
    let mut socket = match welcomed(cx, protocol::WS_URL).await {
        Ok(socket) => socket,
        Err(why) => return why,
    };
    cx.with(|s| s.session = Some(socket.session.clone()));
    let _beside = [
        cx.spawn(read_live),
        cx.spawn(|cx| async move {
            cx.until(|s| s.events() == Events::Connected).await;
            cx.with(|s| {
                s.backoff = Duration::ZERO;
                s.error = None;
            });
            cx.log("Connected");
        }),
    ];
    let _creates = [(); SUB_WINDOW].map(|()| cx.spawn(subscribe));
    loop {
        let url = match notifications(cx, &socket).await {
            Over::Lost(why) => return why,
            Over::Moved(url) => url,
        };
        // Twitch moves the subscriptions. The old connection is used until
        // the new one is welcomed.
        let mut lost = false;
        let old = async {
            while let Over::Moved(_) = notifications(cx, &socket).await {}
            lost = true;
            cx.with(|s| s.session = None);
            std::future::pending::<()>().await;
        };
        let Either::First(new) = race(welcomed(cx, &url), old).await else {
            unreachable!("the old socket's reader never ends");
        };
        match new {
            Ok(new) => {
                cx.with(|s| s.session = Some(new.session.clone()));
                socket = new;
            }
            Err(why) if lost => return why,
            Err(_) => {}
        }
    }
}

/// Opens a connection and waits for Twitch's welcome.
async fn welcomed(cx: &Cx<Twitch>, url: &str) -> Result<Socket, Option<String>> {
    let opening = async {
        let opened = cx.open(Endpoint::ws(url)).await;
        let conn = opened.map_err(|e| Some(e.to_string()))?;
        loop {
            if let Frame::Welcome {
                session,
                keepalive_ms,
            } = frame(cx, &conn).await?
            {
                let keepalive = Duration::from_millis(keepalive_ms);
                return Ok(Socket {
                    conn,
                    session,
                    quiet: keepalive.max(Duration::from_secs(10)) * 2,
                });
            }
        }
    };
    cx.timeout(WELCOME, opening).await.unwrap_or(Err(None))
}

/// Waits for the next message.
async fn frame(cx: &Cx<Twitch>, conn: &Conn) -> Result<Frame, Option<String>> {
    loop {
        let Data::Text(text) = conn.recv().await.map_err(|closed| closed.error)? else {
            continue;
        };
        match protocol::parse_frame(&text) {
            Ok(frame) => return Ok(frame),
            Err(e) => cx.with(|s| s.failed(cx, format!("bad frame: {e}"))),
        }
    }
}

/// Why a connection is done.
enum Over {
    Lost(Option<String>),
    /// Twitch wants the client to move to this address.
    Moved(String),
}

/// Handles messages until the connection is done.
async fn notifications(cx: &Cx<Twitch>, socket: &Socket) -> Over {
    loop {
        match cx.timeout(socket.quiet, frame(cx, &socket.conn)).await {
            Err(_) => return Over::Lost(None),
            Ok(Err(why)) => return Over::Lost(why),
            Ok(Ok(Frame::Reconnect { url })) => return Over::Moved(url),
            Ok(Ok(Frame::Notification { id, kind, event })) => {
                cx.with(|s| s.notified(cx, id, &kind, &event));
            }
            Ok(Ok(Frame::Revocation { kind, status })) => {
                cx.with(|s| s.subs.insert(kind, Sub::Refused(status)));
            }
            Ok(Ok(_)) => {}
        }
    }
}

/// Checks whether the stream is live, once per session, if something uses that.
async fn read_live(cx: Cx<Twitch>) {
    let request = cx.until_some(|s| {
        let live = s.wanted.iter().any(|w| w.group == Group::Live);
        let identity = s.identity.as_ref().filter(|_| live)?;
        Some(s.helix("GET", &protocol::streams_url(&identity.id), None))
    });
    let request = request.await;
    if let Ok((200, body)) = ask(&cx, request).await {
        cx.with(|s| s.stream_live = protocol::parse_stream_live(&body));
    }
}

/// Requests the subscriptions, one after the other. [`SUB_WINDOW`] of these run
/// at the same time.
async fn subscribe(cx: Cx<Twitch>) {
    loop {
        let wanted = cx.until_some(|s| {
            let left = |w: &&Wanted| !s.subs.contains_key(w.kind);
            s.wanted.iter().find(left).cloned()
        });
        let wanted = wanted.await;
        let set = |sub| cx.with(|s| s.subs.insert(wanted.kind.to_owned(), sub));
        let (mut wait, mut renewed) = (RETRY, false);
        loop {
            set(Sub::Sent);
            let (used, create) = cx.until_some(|s| s.create(&wanted)).await;
            match ask(&cx, create).await {
                Ok((202 | 409, _)) => {
                    set(Sub::Active);
                    break;
                }
                Ok((401, _)) if !renewed => {
                    newer_token(&cx, used).await;
                    renewed = true;
                    continue;
                }
                Ok((429 | 500.., _)) => {}
                Ok((status, body)) => {
                    set(Sub::Refused(why(&body, "refused", status)));
                    break;
                }
                Err(why) => cx.with(|s| s.failed(&cx, why)),
            }
            set(Sub::Retrying);
            cx.sleep(wait).await;
            wait = longer(wait);
        }
    }
}

/// Sends an action. `said` is the text of a chat message.
async fn act(cx: Cx<Twitch>, action: Action, request: HttpRequest, said: Option<String>) {
    let sent = send(&cx, action, request).await;
    cx.with(|s| {
        if let Some(text) = said {
            let id = sent.as_ref().ok().and_then(protocol::parse_sent_chat);
            s.chat_answered(&text, id);
        }
        match sent {
            Ok(_) => s.error = None,
            Err(why) => s.failed(&cx, why),
        }
    });
}

/// Sends a request with the token. If Twitch answers 401, it waits for a new
/// token and sends it once more.
async fn send(cx: &Cx<Twitch>, action: Action, request: HttpRequest) -> Result<Json, String> {
    let (what, scope) = action.names();
    let mut renewed = false;
    loop {
        let used = cx.with(|s| s.renewals);
        let (status, body) = ask(cx, request.clone()).await?;
        return match status {
            200 | 202 | 204 => Ok(body),
            401 if renewed => Err(format!("{what} was refused after the token was renewed")),
            401 => {
                newer_token(cx, used).await;
                renewed = true;
                continue;
            }
            403 => Err(format!("{what} needs the token's {scope} scope")),
            _ => Err(why(&body, &format!("{what} refused"), status)),
        };
    }
}

impl Twitch {
    /// Shows and logs a problem.
    fn failed(&mut self, cx: &Cx<Self>, why: String) {
        cx.log(&why);
        self.error = Some(why);
    }

    /// The account, unless the token has expired.
    fn account(&self) -> Option<&Identity> {
        self.identity
            .as_ref()
            .filter(|_| matches!(self.login, Login::In | Login::Checking))
    }

    /// Every permission the extension can use. Asking for all of them once
    /// avoids another sign-in when a mapping needs a new one.
    fn scopes() -> String {
        let mut set: Vec<&'static str> = GROUPS.iter().filter_map(|g| g.scope()).collect();
        for scope in [
            SCOPE_CHAT,
            SCOPE_CLIP,
            SCOPE_BROADCAST,
            SCOPE_ANNOUNCE,
            SCOPE_COMMERCIAL,
            SCOPE_POLLS,
        ] {
            if !set.contains(&scope) {
                set.push(scope);
            }
        }
        set.join(" ")
    }

    /// A request with the token and the client id.
    fn helix(&self, method: &str, url: &str, body: Option<String>) -> HttpRequest {
        let mut request = HttpRequest::new(method, url);
        if let Some(identity) = &self.identity {
            request = request.header("Client-Id", identity.client_id.as_str());
        }
        let request = authorized(request);
        match body {
            Some(body) => request.body("application/json", body),
            None => request,
        }
    }

    /// The request for a subscription, and how often the token was renewed.
    /// `None` while there is no session or the token is being renewed.
    fn create(&self, wanted: &Wanted) -> Option<(u64, HttpRequest)> {
        let session = self.session.as_ref().filter(|_| !self.renewing)?;
        let body = serde_json::json!({
            "type": wanted.kind,
            "version": wanted.version.to_string(),
            "condition": wanted.condition,
            "transport": { "method": "websocket", "session_id": session }
        });
        let body = Some(body.to_string());
        let create = self.helix("POST", protocol::SUBSCRIPTIONS_URL, body);
        Some((self.renewals, create))
    }

    /// Works out which subscriptions are needed and allowed.
    fn want(&mut self) {
        self.wanted.clear();
        self.missing.clear();
        let Some(identity) = self.identity.as_ref().filter(|_| self.login == Login::In) else {
            return;
        };
        for group in self.watched.groups() {
            let held = |scope: &&str| identity.scopes.iter().any(|held| held == scope);
            if let Some(scope) = group.scope().filter(|scope| !held(scope)) {
                self.missing.push((group, scope));
                continue;
            }
            let subscriptions = group.subscriptions(&identity.id).into_iter();
            self.wanted
                .extend(subscriptions.map(|(kind, version, condition)| Wanted {
                    group,
                    kind,
                    version,
                    condition,
                }));
        }
    }

    /// Whether there is anything to subscribe to.
    fn usable(&self) -> bool {
        let refused = |w: &Wanted| matches!(self.subs.get(w.kind), Some(Sub::Refused(_)));
        self.wanted.iter().any(|w| !refused(w))
    }

    /// Starts over with a new connection, including what Twitch refused.
    fn relisten(&mut self, cx: &Cx<Self>) {
        self.subs.clear();
        self.session = None;
        self.resting = false;
        self.backoff = Duration::ZERO;
        self.want();
        self.listening = Some(cx.spawn(listen));
    }

    /// The state of the events, to show.
    fn events(&self) -> Events {
        let active = |w: &Wanted| self.subs.get(w.kind) == Some(&Sub::Active);
        let nothing_wanted = self.wanted.is_empty() && self.missing.is_empty();
        if self.session.is_some() {
            if !self.subs.values().any(|s| *s == Sub::Active) && nothing_wanted {
                return Events::Idle;
            }
            let all = self.missing.is_empty() && self.wanted.iter().all(active);
            return match all {
                true => Events::Connected,
                false => Events::Waiting,
            };
        }
        if nothing_wanted {
            return Events::Idle;
        }
        match self.usable() {
            true => Events::Connecting,
            false => Events::Waiting,
        }
    }

    /// What the page shows.
    fn snapshot(&self, events: Events) -> Snapshot<'_> {
        let state = |w: &Wanted| self.subs.get(w.kind);
        let mut listening: Vec<Group> = Vec::new();
        let mut refused: Vec<(Group, &str)> = Vec::new();
        for Wanted { group, .. } in &self.wanted {
            let kinds = || self.wanted.iter().filter(|w| w.group == *group);
            if !listening.contains(group) && kinds().all(|w| state(w) == Some(&Sub::Active)) {
                listening.push(*group);
            }
            if let Some(why) = kinds().find_map(|w| match state(w) {
                Some(Sub::Refused(why)) => Some(why.as_str()),
                _ => None,
            }) {
                if !refused.iter().any(|(g, _)| g == group) {
                    refused.push((*group, why));
                }
            }
        }
        let count = |sub: Sub| {
            self.wanted
                .iter()
                .filter(|w| state(w) == Some(&sub))
                .count()
        };
        Snapshot {
            login: self.login,
            events,
            who: self.identity.as_ref().map(|i| i.login.as_str()),
            approve_at: self.approve_at.as_deref(),
            signing: self.signing.is_some(),
            listening,
            refused,
            active: count(Sub::Active),
            total: self.wanted.len(),
            busy: count(Sub::Retrying) > 0,
            resting: self.resting,
            missing: &self.missing,
            last: self.last.as_ref(),
            error: self.error.as_deref(),
        }
    }

    /// Records the id of a sent chat message, or removes it if Twitch dropped
    /// it.
    fn chat_answered(&mut self, text: &str, id: Option<String>) {
        if let Some(at) = self
            .own_chat
            .iter()
            .position(|c| c.id.is_some() && c.id == id)
        {
            self.own_chat.remove(at);
            return;
        }
        let unanswered = |c: &OwnChat| c.id.is_none() && c.text == text;
        let Some(at) = self.own_chat.iter().position(unanswered) else {
            return;
        };
        match id {
            Some(id) => self.own_chat[at].id = Some(id),
            None => {
                self.own_chat.remove(at);
            }
        }
    }

    /// Whether an event is a chat message the extension sent. Until Twitch has
    /// answered with its id, the text is compared.
    fn own_echo(&mut self, fact: &protocol::Fact) -> bool {
        let mine = self
            .identity
            .as_ref()
            .is_some_and(|i| fact.kind == "channel.chat.message" && i.id == fact.user_id);
        if !mine {
            return false;
        }
        let Some(at) = self.own_chat.iter().position(|c| match &c.id {
            Some(id) => *id == fact.id,
            None => c.text == fact.message,
        }) else {
            return false;
        };
        match self.own_chat[at].id {
            Some(_) => drop(self.own_chat.remove(at)),
            None => self.own_chat[at].id = Some(fact.id.clone()),
        }
        true
    }

    /// The token was checked and is valid.
    fn checked(&mut self, cx: &Cx<Self>, identity: Identity) {
        if !self.renewing {
            self.renew_in(cx, renewal_in(identity.expires_ms));
        }
        let stored = serde_json::to_string(&identity).unwrap_or_default();
        cx.store(K_IDENTITY, stored);
        cx.log(format!("Signed in as {}", identity.login));
        self.identity = Some(identity);
        self.login = Login::In;
        self.error = None;
        self.want();
    }

    /// Renews the token now, unless that is happening already.
    fn renew(&mut self, cx: &Cx<Self>) {
        if !self.renewing {
            self.renewing = true;
            self.renew_in(cx, Duration::ZERO);
        }
    }

    fn renew_in(&mut self, cx: &Cx<Self>, wait: Duration) {
        self.renewal = Some(cx.spawn(move |cx| keep_token(cx, wait)));
    }

    /// Stores a renewed token. The connection isn't affected.
    fn renewed(&mut self, cx: &Cx<Self>, token: &Token) {
        store_token(cx, token);
        cx.log("Token renewed");
        self.renewing = false;
        self.renewals += 1;
        self.error = None;
        // The permissions may have changed, which can allow more groups.
        if let Some(identity) = self.identity.as_mut() {
            identity.scopes = token.scopes.clone();
        }
        self.want();
    }

    /// Stores the token of a new sign-in, which can be for another account.
    fn signed_in(&mut self, cx: &Cx<Self>, token: &Token) {
        store_token(cx, token);
        self.identity = None;
        self.error = None;
        self.leave(cx, Login::Checking);
        self.checking = Some(cx.spawn(|cx| async move {
            cx.sleep(Duration::from_millis(500)).await;
            identify(cx).await;
        }));
    }

    /// The token can't be used or renewed. It stays in the keyring until
    /// Forget.
    fn signed_out(&mut self, cx: &Cx<Self>, login: Login, why: String) {
        self.leave(cx, login);
        self.failed(cx, why);
    }

    /// Stops everything that used the token.
    fn leave(&mut self, cx: &Cx<Self>, login: Login) {
        self.login = login;
        self.checking = None;
        self.renewal = None;
        self.renewing = false;
        self.actions.clear();
        self.own_chat.clear();
        self.relisten(cx);
    }

    fn cancel_sign_in(&mut self) {
        self.signing = None;
        self.approve_at = None;
    }

    /// Starts over: the token check, the connection and the subscriptions. A
    /// renewal continues, since Twitch may have used up the old token already.
    fn reconnect(&mut self, cx: &Cx<Self>) {
        self.login = Login::Checking;
        self.error = None;
        self.relisten(cx);
        self.checking = Some(cx.spawn(check));
    }

    /// Signs out and deletes the account.
    fn forget(&mut self, cx: &Cx<Self>) {
        for slot in [SECRET_AUTH, SECRET_REFRESH] {
            cx.unstore_secret(slot);
        }
        cx.unstore(K_IDENTITY);
        cx.log("Signed out");
        self.cancel_sign_in();
        self.identity = None;
        self.leave(cx, Login::Out);
        self.stream_live = false;
        self.last = None;
        self.error = None;
    }

    fn pressed(&mut self, cx: &Cx<Self>, button: &str) {
        match button {
            "connect" if self.signing.is_none() => {
                self.error = None;
                self.signing = Some(cx.spawn(sign_in));
            }
            "cancel" => self.cancel_sign_in(),
            "forget" => self.forget(cx),
            "reconnect" => self.reconnect(cx),
            _ => {}
        }
    }

    /// Runs a method. Returns an error if it can't be sent.
    fn call(&mut self, cx: &Cx<Self>, method: &str, args: &[Value]) -> Result<(), String> {
        let text = |i: usize| args.get(i).and_then(Value::as_str).unwrap_or_default();
        let number = |i: usize| args.get(i).and_then(Value::as_f64);
        let user = self.account().map(|i| i.id.clone());
        let user = || user.as_deref().ok_or("Not signed in.");
        let (action, request) = match method {
            "clip" => {
                let title = up_to(TITLE_MAX, "A clip title", text(0))?;
                let url = protocol::clip_url(user()?, title);
                (Action::Clip, self.helix("POST", &url, None))
            }
            "marker" => {
                let description = up_to(TITLE_MAX, "A marker's description", text(0))?;
                let body = protocol::marker_body(user()?, description);
                let request = self.helix("POST", protocol::MARKER_URL, Some(body));
                (Action::Marker, request)
            }
            "chat" => {
                let message = filled(CHAT_MAX, "A chat message", text(0))?;
                let body = protocol::chat_body(user()?, user()?, message);
                let request = self.helix("POST", protocol::CHAT_URL, Some(body));
                (Action::Chat, request)
            }
            "announce" => {
                let message = filled(CHAT_MAX, "An announcement", text(0))?;
                let body = protocol::announce_body(user()?, user()?, message);
                let request = self.helix("POST", protocol::ANNOUNCE_URL, Some(body));
                (Action::Announce, request)
            }
            "title" => {
                let title = filled(TITLE_MAX, "A title", text(0))?;
                let body = protocol::title_body(title);
                let request = self.helix("PATCH", &protocol::channel_url(user()?), Some(body));
                (Action::Title, request)
            }
            "commercial" => {
                // The lengths Twitch allows.
                let seconds = number(0).unwrap_or(60.0);
                if !(30.0..=180.0).contains(&seconds) || (seconds % 30.0) != 0.0 {
                    return Err("A commercial runs 30 to 180 seconds, in 30s steps.".into());
                }
                let body = protocol::commercial_body(user()?, seconds as u64);
                let request = self.helix("POST", protocol::COMMERCIAL_URL, Some(body));
                (Action::Commercial, request)
            }
            "poll" => {
                let title = filled(POLL_TITLE_MAX, "A poll's title", text(0))?;
                let choices = (1..=5).map(text).filter(|choice| !choice.is_empty());
                let choices = choices
                    .map(|choice| up_to(CHOICE_MAX, "A poll's choice", choice))
                    .collect::<Result<Vec<_>, _>>()?;
                if choices.len() < 2 {
                    return Err("A poll needs two choices.".into());
                }
                let seconds = number(6).unwrap_or(POLL_SECONDS);
                if !(15.0..=1800.0).contains(&seconds) {
                    return Err("A poll runs 15 to 1800 seconds.".into());
                }
                let body = protocol::poll_body(user()?, title, &choices, seconds as u64);
                let request = self.helix("POST", protocol::POLLS_URL, Some(body));
                (Action::Poll, request)
            }
            _ => return Err("No such method.".into()),
        };
        let said = (action == Action::Chat).then(|| protocol::typed(text(0)).to_owned());
        if let Some(text) = said.clone() {
            if self.own_chat.len() >= OWN_CHAT_MAX {
                self.own_chat.pop_front();
            }
            self.own_chat.push_back(OwnChat { text, id: None });
        }
        self.actions.retain(|action| !action.is_finished());
        let sending = cx.spawn(move |cx| act(cx, action, request, said));
        self.actions.push(sending);
        Ok(())
    }

    /// Handles an event: sets the fields and fires its signal.
    fn notified(&mut self, cx: &Cx<Self>, id: String, kind: &str, event: &Json) {
        if !id.is_empty() {
            if self.seen.contains(&id) {
                return;
            }
            if self.seen.len() >= SEEN_MAX {
                self.seen.pop_front();
            }
            self.seen.push_back(id);
        }
        let Some(fact) = protocol::decode(kind, event) else {
            return;
        };
        if self.own_echo(&fact) {
            return;
        }
        match fact.kind.as_str() {
            "stream.online" => self.stream_live = true,
            "stream.offline" => self.stream_live = false,
            _ => {}
        }
        if let Some((name, value)) = signal_of(&fact) {
            cx.signal(name, value);
        }
        self.last = Some(fact);
    }
}

/// `text` if it has at most `max` characters, or an error about `what`.
fn up_to<'a>(max: usize, what: &str, text: &'a str) -> Result<&'a str, String> {
    match text.chars().count() <= max {
        true => Ok(text),
        false => Err(format!("{what} can have up to {max} characters.")),
    }
}

/// The same for a text that can't be empty.
fn filled<'a>(max: usize, what: &str, text: &'a str) -> Result<&'a str, String> {
    match text.is_empty() {
        true => Err(format!("{what} can't be empty.")),
        false => up_to(max, what, text),
    }
}

fn store_token(cx: &Cx<Twitch>, token: &Token) {
    cx.store_secret(SECRET_AUTH, format!("Bearer {}", token.access));
    if let Some(refresh) = &token.refresh {
        cx.store_secret(SECRET_REFRESH, refresh.clone());
    }
}

impl App for Twitch {
    fn manifest() -> Manifest {
        crate::manifest::build()
    }

    async fn start(cx: Cx<Self>) {
        cx.with(|s| {
            s.login = Login::Checking;
            s.relisten(&cx);
            s.checking = Some(cx.spawn(|cx| async move {
                // The account comes first: renewing the token needs its
                // client id.
                let stored = cx.load(K_IDENTITY).await;
                let identity = stored.and_then(|text| serde_json::from_str(&text).ok());
                cx.with(|s| s.identity = identity);
                check(cx).await;
            }));
        });
    }

    fn event(&mut self, cx: &Cx<Self>, event: Event) {
        match event {
            Event::Watched { fields, signals } => {
                self.watched = Watched { fields, signals };
                self.want();
            }
            Event::Ui {
                event: UiEvent::Pressed { id },
                ..
            } => self.pressed(cx, &id),
            Event::Call {
                id, method, args, ..
            } => {
                let sent = self.call(cx, &method, &args);
                cx.reply(id, sent.is_ok());
                if let Err(why) = sent {
                    self.failed(cx, why);
                }
            }
            _ => {}
        }
    }

    fn publish(&self, cx: &Cx<Self>) {
        let events = self.events();
        let none = protocol::Fact::default();
        let fact = self.last.as_ref().unwrap_or(&none);
        let user = self.identity.as_ref().map(|i| i.login.as_str());
        let connected = self.login == Login::In && events == Events::Connected;
        cx.field("connected", connected);
        cx.field("live", self.stream_live);
        for (name, text) in [
            ("user", user.unwrap_or_default()),
            ("event", &fact.kind),
            ("user_name", &fact.user),
            ("message", &fact.message),
            ("reward", &fact.reward),
            ("input", &fact.input),
            ("poll_title", &fact.title),
            ("poll_status", &fact.status),
            ("poll_winner", &fact.winner),
            ("error", self.error.as_deref().unwrap_or_default()),
        ] {
            cx.field(name, text);
        }
        for (name, number) in [
            ("poll_votes", fact.votes),
            ("bits", fact.bits),
            ("tier", fact.tier),
            ("months", fact.months),
            ("viewers", fact.viewers),
            ("hype_level", fact.level),
            ("hype_progress", fact.progress),
            ("hype_goal", fact.goal),
        ] {
            cx.field(name, number);
        }
        let snapshot = self.snapshot(events);
        cx.page(PAGE, page::view(&snapshot));
        cx.status(Some(page::bar(&snapshot)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vrc_we_sdk::{Command, Does, Extension, Tone};

    type Module = Tasks<Twitch>;

    fn answer(status: u16, body: &str) -> Result<vrc_we_sdk::HttpResponse, String> {
        Ok(vrc_we_sdk::HttpResponse {
            status,
            headers: Vec::new(),
            body: Data::Text(body.into()),
            certificate: None,
        })
    }

    fn frame(socket: u64, kind: &str, payload: &str) -> Event {
        Event::Received {
            id: socket,
            data: Data::Text(format!(
                r#"{{"metadata":{{"message_type":"{kind}"}},"payload":{payload}}}"#
            )),
        }
    }

    /// `socket` opens and Twitch welcomes it.
    fn welcome(t: &mut Module, socket: u64, session: &str) -> Vec<Command> {
        t.handle(Event::Opened {
            id: socket,
            answer: None,
            certificate: None,
        });
        t.handle(frame(
            socket,
            "session_welcome",
            &format!(r#"{{"session":{{"id":"{session}","keepalive_timeout_seconds":30}}}}"#),
        ))
    }

    /// The requests to `url` in `out`, by id.
    fn requests_to(out: &[Command], url: &str) -> Vec<u64> {
        out.iter()
            .filter_map(|c| match c {
                Command::Http { id, url: to, .. } if to.starts_with(url) => Some(*id),
                _ => None,
            })
            .collect()
    }

    fn request_to(out: &[Command], url: &str) -> u64 {
        *requests_to(out, url)
            .first()
            .unwrap_or_else(|| panic!("a request to {url}: {out:?}"))
    }

    /// The socket `out` opens.
    fn opened(out: &[Command]) -> Option<u64> {
        out.iter().find_map(|c| match c {
            Command::Open { id, .. } => Some(*id),
            _ => None,
        })
    }

    fn field(out: &[Command], name: &str) -> Option<Value> {
        out.iter().rev().find_map(|c| match c {
            Command::Field { name: n, value } if n == name => Some(value.clone()),
            _ => None,
        })
    }

    /// Whether `out` answers call `id` with `yes`.
    fn replied(out: &[Command], id: u64, yes: bool) -> bool {
        out.iter().any(|c| {
            matches!(c, Command::Reply { id: i, value: Value::Bool(b) } if *i == id && *b == yes)
        })
    }

    fn call(t: &mut Module, id: u64, method: &str, args: Vec<Value>) -> Vec<Command> {
        t.handle(Event::Call {
            id,
            method: method.into(),
            args,
            from: None,
        })
    }

    /// The JSON body of the first `method` request to `url`.
    fn helix<'a>(out: &'a [Command], method: &str, url: &str) -> Option<&'a str> {
        out.iter().find_map(|c| match c {
            Command::Http {
                method: m,
                url: u,
                body: Some(Data::Text(b)),
                ..
            } if m == method && u.starts_with(url) => Some(b.as_str()),
            _ => None,
        })
    }

    /// The status bar line `out` publishes.
    fn line(out: &[Command]) -> Option<(Tone, String)> {
        out.iter().rev().find_map(|c| match c {
            Command::Status(Some(s)) => Some((s.tone, s.label.clone())),
            _ => None,
        })
    }

    fn page(out: &[Command]) -> Option<String> {
        out.iter().rev().find_map(|c| match c {
            Command::Page { view, .. } => Some(format!("{view:?}")),
            _ => None,
        })
    }

    fn every_scope() -> Vec<&'static str> {
        GROUPS.iter().filter_map(|g| g.scope()).collect()
    }

    fn validated(scopes: &[&str]) -> Result<vrc_we_sdk::HttpResponse, String> {
        let scopes = serde_json::to_string(scopes).unwrap();
        answer(
            200,
            &format!(
                r#"{{"client_id":"cid","login":"streamer","scopes":{scopes},"user_id":"1337","expires_in":3600}}"#
            ),
        )
    }

    /// A module started and signed in the way a launch does.
    fn signed_in(scopes: &[&str]) -> Module {
        signs_in(scopes).0
    }

    /// A module that started with a token in the keyring, and the request that
    /// checks it.
    fn launched(identity: Option<&str>) -> (Module, u64) {
        let mut t = Module::default();
        t.handle(Event::Start);
        t.handle(Event::Loaded {
            key: K_IDENTITY.into(),
            value: identity.map(str::to_owned),
        });
        let out = t.handle(Event::SecretLoaded {
            slot: SECRET_AUTH.into(),
            value: Some("Bearer x".into()),
        });
        let check = request_to(&out, protocol::VALIDATE_URL);
        (t, check)
    }

    /// The same after the check, and the timer for the token's renewal.
    fn signs_in(scopes: &[&str]) -> (Module, String) {
        let (mut t, check) = launched(None);
        let out = t.handle(Event::Http {
            id: check,
            response: validated(scopes),
        });
        let renewal = timer(&out, Duration::from_millis(3_540_000))
            .expect("an hour less the minute it renews ahead");
        (t, renewal)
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

    fn fire(t: &mut Module, timer: String) -> Vec<Command> {
        t.handle(Event::Timer {
            id: timer,
            at_ms: 0,
        })
    }

    fn events(t: &Module) -> Events {
        t.cx().with(|s| s.events())
    }

    fn login(t: &Module) -> Login {
        t.cx().with(|s| s.login)
    }

    fn error(t: &Module) -> Option<String> {
        t.cx().with(|s| s.error.clone())
    }

    fn watch(t: &mut Module, fields: &[&str], signals: &[&str]) -> Vec<Command> {
        let names = |n: &[&str]| n.iter().map(|s| (*s).to_owned()).collect();
        t.handle(Event::Watched {
            fields: names(fields),
            signals: names(signals),
        })
    }

    /// A module that is signed in with every scope, uses `signals` and has a
    /// welcomed socket. Returns the module, the socket and the commands sent
    /// after the welcome.
    fn welcomed(signals: &[&str]) -> (Module, u64, Vec<Command>) {
        let mut t = signed_in(&every_scope());
        let out = watch(&mut t, &[], signals);
        let socket = opened(&out).expect("demand opens a socket");
        let out = welcome(&mut t, socket, "s1");
        (t, socket, out)
    }

    /// Answers every subscription request in `out`, and those that follow, with
    /// `status`.
    fn answer_creates(t: &mut Module, out: Vec<Command>, status: u16) -> Vec<Command> {
        let mut out = out;
        let mut all = Vec::new();
        loop {
            let ids = requests_to(&out, protocol::SUBSCRIPTIONS_URL);
            all.append(&mut out);
            if ids.is_empty() {
                return all;
            }
            for id in ids {
                out.extend(t.handle(Event::Http {
                    id,
                    response: answer(status, r#"{"message":"said no"}"#),
                }));
            }
        }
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

    #[test]
    fn a_mapping_can_only_send_the_things_it_is_for() {
        // Signing out and reconnecting are only on the page, so no trigger can
        // run them.
        let manifest = Module::default().manifest();
        let actions: Vec<String> = manifest
            .actions
            .iter()
            .map(|a| match &a.does {
                Does::Call(method) => method.clone(),
                Does::Set => "set".into(),
            })
            .collect();
        let sends = [
            "chat",
            "clip",
            "marker",
            "announce",
            "title",
            "commercial",
            "poll",
        ];
        assert_eq!(actions, sends);
        let methods: Vec<&str> = manifest
            .namespace
            .as_ref()
            .expect("a namespace")
            .methods
            .iter()
            .map(|m| m.name.as_str())
            .collect();
        assert_eq!(methods, sends, "each action calls its method");
    }

    /// Twitch closes a socket that has no subscriptions after ten seconds, so
    /// none opens while nothing is used. The page and the status bar then say
    /// signed in.
    #[test]
    fn with_nothing_to_subscribe_no_socket_opens() {
        let mut t = Module::default();
        let out = t.handle(Event::Start);
        assert_eq!(opened(&out), None);
        let mut t = signed_in(&[]);
        let out = watch(&mut t, &["user", "error"], &[]);
        assert_eq!(opened(&out), None, "its own state needs no event");
        assert_eq!(events(&t), Events::Idle);
        let mut t = signed_in(&[]);
        let out = watch(&mut t, &[], &["redeemed"]);
        assert_eq!(
            opened(&out),
            None,
            "nothing can be subscribed without the scope"
        );
        assert_eq!(events(&t), Events::Waiting, "it waits for the user");
        assert_eq!(
            line(&out),
            Some((Tone::Waiting, "Waiting".to_owned())),
            "{out:?}"
        );
        assert!(
            page(&out).is_some_and(|p| p.contains("channel:read:redemptions")),
            "the page says which scope: {out:?}"
        );
    }

    /// At most [`SUB_WINDOW`] requests are open together, and it reads connected
    /// once Twitch has confirmed them all.
    #[test]
    fn demand_connects_and_subscribes_within_its_window_until_connected() {
        let mut t = signed_in(&every_scope());
        let out = watch(&mut t, &["event"], &[]);
        let socket = opened(&out).expect("a socket");
        assert_eq!(events(&t), Events::Connecting);
        assert_eq!(line(&out), Some((Tone::Waiting, "Connecting".to_owned())));

        let mut out = welcome(&mut t, socket, "s1");
        assert_eq!(
            requests_to(&out, protocol::SUBSCRIPTIONS_URL).len(),
            SUB_WINDOW,
            "the first go out with the welcome, within Twitch's ten seconds"
        );
        assert_eq!(events(&t), Events::Waiting);
        assert_eq!(
            field(&out, "connected"),
            None,
            "it is false until Twitch confirms"
        );
        let mut created = 0;
        loop {
            let ids = requests_to(&out, protocol::SUBSCRIPTIONS_URL);
            if ids.is_empty() {
                break;
            }
            assert!(ids.len() <= SUB_WINDOW, "{}", ids.len());
            assert_ne!(
                events(&t),
                Events::Connected,
                "some requests are still open"
            );
            created += ids.len();
            let mut next = Vec::new();
            for id in ids {
                next.extend(t.handle(Event::Http {
                    id,
                    response: answer(202, "{}"),
                }));
            }
            out = next;
        }
        assert_eq!(created, 16);
        assert_eq!(events(&t), Events::Connected);
        assert_eq!(field(&out, "connected"), Some(Value::Bool(true)));
        assert_eq!(line(&out), Some((Tone::Good, "Connected".to_owned())));
        assert!(page(&out).is_some_and(|p| p.contains("Listening for")));
    }

    #[test]
    fn reading_connected_holds_a_socket_open_with_the_group_that_needs_no_scope() {
        let mut t = signed_in(&[]);
        let out = watch(&mut t, &["connected"], &[]);
        let socket = opened(&out).expect("a socket");
        let out = welcome(&mut t, socket, "s1");
        let out = answer_creates(&mut t, out, 202);
        assert_eq!(field(&out, "connected"), Some(Value::Bool(true)));
    }

    /// After a refusal it doesn't ask again until the user presses Reconnect.
    /// Until then the page shows the reason.
    #[test]
    fn a_refused_group_waits_with_its_reason_and_never_loops() {
        let (mut t, socket, out) = welcomed(&["redeemed"]);
        let out = answer_creates(&mut t, out, 403);
        assert_eq!(events(&t), Events::Waiting);
        assert_eq!(line(&out), Some((Tone::Waiting, "Waiting".to_owned())));
        assert!(
            page(&out).is_some_and(|p| p.contains("said no")),
            "Twitch's reason is on the page: {out:?}"
        );

        let out = t.handle(Event::Closed {
            id: socket,
            error: None,
            close: None,
        });
        assert_eq!(opened(&out), None);
        let rest = timer(&out, RETRY).expect("a wait");
        let out = fire(&mut t, rest);
        assert_eq!(opened(&out), None, "asking again would get the same answer");

        let out = t.handle(Event::Ui {
            page: PAGE.into(),
            event: UiEvent::Pressed {
                id: "reconnect".into(),
            },
        });
        assert!(out
            .iter()
            .any(|c| matches!(c, Command::LoadSecret { slot } if slot == SECRET_AUTH)));
        assert_eq!(t.cx().with(|s| s.subs.len()), 0, "Reconnect asks again");
    }

    /// Twitch moves the subscriptions to the new socket, so none is requested
    /// again, and nothing changes when the old socket closes.
    #[test]
    fn a_requested_reconnect_stays_connected() {
        let (mut t, old, out) = welcomed(&["cheered"]);
        answer_creates(&mut t, out, 202);
        assert_eq!(events(&t), Events::Connected);
        let out = t.handle(frame(
            old,
            "session_reconnect",
            r#"{"session":{"reconnect_url":"wss://edge.example/ws"}}"#,
        ));
        let new = opened(&out).expect("the replacement");
        assert_eq!(
            events(&t),
            Events::Connected,
            "the old socket is still in use"
        );

        let out = welcome(&mut t, new, "s2");
        assert!(
            out.iter()
                .any(|c| matches!(c, Command::Close { id } if *id == old)),
            "the old socket closes once the new one is welcomed: {out:?}"
        );
        assert!(requests_to(&out, protocol::SUBSCRIPTIONS_URL).is_empty());
        assert_eq!(events(&t), Events::Connected);

        let out = t.handle(Event::Closed {
            id: old,
            error: None,
            close: None,
        });
        assert_eq!(opened(&out), None);
        assert_eq!(events(&t), Events::Connected);

        let stale = welcome(&mut t, old, "s3");
        assert_eq!(
            t.cx().with(|s| s.session.clone()).as_deref(),
            Some("s2"),
            "a socket that isn't expected can't start a session: {stale:?}"
        );
    }

    /// The subscriptions stay even if the old socket closes first.
    #[test]
    fn the_old_socket_closing_before_the_new_welcome_keeps_the_subscriptions() {
        let (mut t, old, out) = welcomed(&["cheered"]);
        answer_creates(&mut t, out, 202);
        let out = t.handle(frame(
            old,
            "session_reconnect",
            r#"{"session":{"reconnect_url":"wss://edge.example/ws"}}"#,
        ));
        let new = opened(&out).expect("the replacement");
        let out = t.handle(Event::Closed {
            id: old,
            error: None,
            close: None,
        });
        assert_eq!(opened(&out), None, "the replacement is already on its way");
        let out = welcome(&mut t, new, "s2");
        assert!(requests_to(&out, protocol::SUBSCRIPTIONS_URL).is_empty());
        assert_eq!(events(&t), Events::Connected);
    }

    /// If the new socket fails, the old one still has its subscriptions and
    /// stays in use.
    #[test]
    fn a_replacement_that_never_opens_leaves_the_old_socket_in_use() {
        let (mut t, old, out) = welcomed(&["cheered"]);
        answer_creates(&mut t, out, 202);
        let moved = || {
            frame(
                old,
                "session_reconnect",
                r#"{"session":{"reconnect_url":"wss://edge.example/ws"}}"#,
            )
        };
        let new = opened(&t.handle(moved())).expect("the replacement");
        let out = t.handle(Event::Closed {
            id: new,
            error: Some("refused".into()),
            close: None,
        });
        assert_eq!(opened(&out), None);
        assert_eq!(events(&t), Events::Connected);
        assert!(
            opened(&t.handle(moved())).is_some(),
            "Twitch can ask it to move again"
        );
    }

    /// The subscriptions end with a lost socket. Another one opens after a wait,
    /// which grows until a connection works.
    #[test]
    fn a_lost_socket_comes_back_after_a_growing_wait_and_subscribes_again() {
        let (mut t, socket, out) = welcomed(&["cheered"]);
        answer_creates(&mut t, out, 202);
        let out = t.handle(Event::Closed {
            id: socket,
            error: None,
            close: None,
        });
        let rest = timer(&out, RETRY).expect("the shortest wait");
        assert_eq!(opened(&out), None);
        assert_eq!(field(&out, "connected"), Some(Value::Bool(false)));
        assert_eq!(line(&out), Some((Tone::Waiting, "Connecting".to_owned())));

        let out = fire(&mut t, rest);
        let again = opened(&out).expect("it opens again");
        let out = t.handle(Event::Closed {
            id: again,
            error: Some("refused".into()),
            close: None,
        });
        let rest = timer(&out, RETRY * 2).expect("a longer one");

        let out = fire(&mut t, rest);
        let third = opened(&out).expect("it opens again");
        let out = welcome(&mut t, third, "s2");
        assert_eq!(
            requests_to(&out, protocol::SUBSCRIPTIONS_URL).len(),
            1,
            "the subscriptions ended with the session"
        );
        answer_creates(&mut t, out, 202);
        let out = t.handle(Event::Closed {
            id: third,
            error: None,
            close: None,
        });
        assert!(
            timer(&out, RETRY).is_some(),
            "connected resets the wait: {out:?}"
        );
    }

    /// A notification shows that the connection works. One that arrives twice is
    /// handled once.
    #[test]
    fn a_notification_resets_the_watchdog_and_a_repeat_counts_once() {
        let (mut t, socket, _) = welcomed(&["cheered"]);
        let cheer = Event::Received {
            id: socket,
            data: Data::Text(
                r#"{"metadata":{"message_type":"notification","message_id":"m1","subscription_type":"channel.cheer"},"payload":{"event":{"user_name":"a","bits":5,"message":"hi"}}}"#
                    .into(),
            ),
        };
        let out = t.handle(cheer.clone());
        assert!(timer(&out, Duration::from_millis(60_000)).is_some());
        assert!(out.iter().any(|c| matches!(c, Command::Signal { .. })));
        let out = t.handle(cheer);
        assert!(!out.iter().any(|c| matches!(c, Command::Signal { .. })));
    }

    #[test]
    fn a_frame_from_a_socket_it_doesnt_know_changes_nothing() {
        let (mut t, _, _) = welcomed(&["cheered"]);
        let out = t.handle(Event::Received {
            id: 999,
            data: Data::Text(
                r#"{"metadata":{"message_type":"notification","subscription_type":"channel.cheer"},"payload":{"event":{"user_name":"a","bits":5}}}"#
                    .into(),
            ),
        });
        assert!(!out.iter().any(|c| matches!(c, Command::Signal { .. })));
        assert_eq!(field(&out, "bits"), None);
    }

    #[test]
    fn a_renewal_while_connected_opens_nothing_and_a_create_waits_for_one() {
        let (mut t, _, out) = welcomed(&["cheered", "raided"]);
        let creates = requests_to(&out, protocol::SUBSCRIPTIONS_URL);
        // The token expired during a request, which waits for the new one.
        let out = t.handle(Event::Http {
            id: creates[0],
            response: answer(401, "{}"),
        });
        assert!(out
            .iter()
            .any(|c| matches!(c, Command::LoadSecret { slot } if slot == SECRET_REFRESH)));
        assert!(
            requests_to(&out, protocol::SUBSCRIPTIONS_URL).is_empty(),
            "the old token would be refused again"
        );
        let out = t.handle(Event::SecretLoaded {
            slot: SECRET_REFRESH.into(),
            value: Some("r1".into()),
        });
        let renew = request_to(&out, protocol::TOKEN_URL);
        let out = t.handle(Event::Http {
            id: renew,
            response: answer(
                200,
                &format!(
                    r#"{{"access_token":"new","refresh_token":"r2","expires_in":3600,"scope":{}}}"#,
                    serde_json::to_string(&every_scope()).unwrap()
                ),
            ),
        });
        assert_eq!(opened(&out), None, "the socket stays open during a renewal");
        assert!(out
            .iter()
            .any(|c| matches!(c, Command::StoreSecret { slot, value }
            if slot == SECRET_AUTH && value == "Bearer new")));
        assert!(out
            .iter()
            .any(|c| matches!(c, Command::StoreSecret { slot, value }
            if slot == SECRET_REFRESH && value == "r2")));
        assert_eq!(requests_to(&out, protocol::SUBSCRIPTIONS_URL).len(), 1);
        let mut rest = out;
        rest.extend(t.handle(Event::Http {
            id: creates[1],
            response: answer(202, "{}"),
        }));
        answer_creates(&mut t, rest, 202);
        assert_eq!(events(&t), Events::Connected);
    }

    /// After Forget, no late answer or timer brings the account or a socket
    /// back.
    #[test]
    fn forgetting_drops_every_late_answer_and_nothing_reconnects() {
        let (mut t, socket, out) = welcomed(&["cheered"]);
        let create = request_to(&out, protocol::SUBSCRIPTIONS_URL);
        let chat = t.handle(Event::Call {
            id: 1,
            method: "chat".into(),
            args: vec![Value::Text("hi".into())],
            from: None,
        });
        let chat = request_to(&chat, protocol::CHAT_URL);
        let out = t.handle(Event::Ui {
            page: PAGE.into(),
            event: UiEvent::Pressed {
                id: "forget".into(),
            },
        });
        assert!(out
            .iter()
            .any(|c| matches!(c, Command::UnstoreSecret { slot } if slot == SECRET_AUTH)));
        assert!(out
            .iter()
            .any(|c| matches!(c, Command::Close { id } if *id == socket)));
        assert_eq!(line(&out), Some((Tone::Idle, "Not signed in".to_owned())));
        for event in [
            Event::Http {
                id: create,
                response: answer(202, "{}"),
            },
            Event::Http {
                id: chat,
                response: answer(401, "{}"),
            },
            Event::Closed {
                id: socket,
                error: None,
                close: None,
            },
            Event::SecretLoaded {
                slot: SECRET_AUTH.into(),
                value: Some("Bearer late".into()),
            },
        ] {
            let out = t.handle(event);
            assert_eq!(opened(&out), None, "{out:?}");
            assert!(requests_to(&out, "https://").is_empty(), "{out:?}");
            assert!(out.iter().all(|c| !matches!(c, Command::LoadSecret { .. })));
        }
        assert_eq!(login(&t), Login::Out);
    }

    /// A locked keyring looks the same as one without a token, so nothing is
    /// deleted that a later launch or Reconnect could use.
    #[test]
    fn a_token_that_cant_be_read_forgets_nothing() {
        let mut t = Module::default();
        t.handle(Event::Start);
        let identity =
            r#"{"id":"1337","login":"streamer","client_id":"cid","scopes":[],"expires_ms":1000}"#;
        t.handle(Event::Loaded {
            key: K_IDENTITY.into(),
            value: Some(identity.into()),
        });
        let out = t.handle(Event::SecretLoaded {
            slot: SECRET_AUTH.into(),
            value: None,
        });
        assert_eq!(login(&t), Login::Out);
        assert!(out
            .iter()
            .all(|c| !matches!(c, Command::UnstoreSecret { .. } | Command::Unstore { .. })));
        assert_eq!(
            t.cx()
                .with(|s| s.identity.as_ref().map(|i| i.login.clone())),
            Some("streamer".to_owned())
        );
        assert_eq!(line(&out), Some((Tone::Idle, "Not signed in".to_owned())));
        let page = page(&out).expect("a page");
        assert!(
            page.contains("reconnect"),
            "the keyring can be unlocked by now: {page}"
        );
        assert!(page.contains("forget"));
    }

    /// Each refused action is sent once more after a single renewal.
    #[test]
    fn overlapping_refused_actions_each_repeat_their_own_request_once() {
        let mut t = signed_in(&[SCOPE_CHAT]);
        let call = |t: &mut Module, id, text: &str| {
            let out = t.handle(Event::Call {
                id,
                method: "chat".into(),
                args: vec![Value::Text(text.into())],
                from: None,
            });
            request_to(&out, protocol::CHAT_URL)
        };
        let first = call(&mut t, 1, "first");
        let second = call(&mut t, 2, "second");
        let refused = |id| Event::Http {
            id,
            response: answer(401, "{}"),
        };
        let out = t.handle(refused(first));
        assert_eq!(
            out.iter()
                .filter(|c| matches!(c, Command::LoadSecret { slot } if slot == SECRET_REFRESH))
                .count(),
            1
        );
        let out = t.handle(refused(second));
        assert!(
            !out.iter().any(|c| matches!(c, Command::LoadSecret { .. })),
            "one renewal serves both"
        );
        let out = t.handle(Event::SecretLoaded {
            slot: SECRET_REFRESH.into(),
            value: Some("r1".into()),
        });
        let out = t.handle(Event::Http {
            id: request_to(&out, protocol::TOKEN_URL),
            response: answer(
                200,
                r#"{"access_token":"new","refresh_token":"r2","expires_in":3600,"scope":["user:write:chat"]}"#,
            ),
        });
        let bodies: Vec<String> = out
            .iter()
            .filter_map(|c| match c {
                Command::Http {
                    url,
                    body: Some(Data::Text(b)),
                    ..
                } if url == protocol::CHAT_URL => Some(b.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(bodies.len(), 2);
        assert!(bodies[0].contains("first") && bodies[1].contains("second"));
        let again = requests_to(&out, protocol::CHAT_URL);
        let out = t.handle(refused(again[0]));
        assert!(
            !out.iter().any(|c| matches!(c, Command::LoadSecret { .. })),
            "a second refusal is reported"
        );
        assert!(error(&t).is_some_and(|e| e.contains("after the token was renewed")));
    }

    /// `live` is read when something uses it, and only changes with its own two
    /// events.
    #[test]
    fn live_survives_other_events_and_starts_from_what_twitch_says() {
        let (mut t, socket, out) = welcomed(&["went_live", "cheered"]);
        let read = request_to(&out, protocol::STREAMS_URL);
        let out = t.handle(Event::Http {
            id: read,
            response: answer(200, r#"{"data":[{"type":"live"}]}"#),
        });
        assert_eq!(field(&out, "live"), Some(Value::Bool(true)));
        let cheer = Event::Received {
            id: socket,
            data: Data::Text(
                r#"{"metadata":{"message_type":"notification","subscription_type":"channel.cheer"},"payload":{"event":{"user_name":"a","bits":5}}}"#
                    .into(),
            ),
        };
        let out = t.handle(cheer);
        assert_eq!(field(&out, "bits"), Some(Value::Number(5.0)));
        assert_eq!(field(&out, "live"), None, "unchanged, so unsent");
        assert!(t.cx().with(|s| s.stream_live));
        let out = t.handle(Event::Received {
            id: socket,
            data: Data::Text(
                r#"{"metadata":{"message_type":"notification","subscription_type":"stream.offline"},"payload":{"event":{}}}"#
                    .into(),
            ),
        });
        assert_eq!(field(&out, "live"), Some(Value::Bool(false)));
    }

    #[test]
    fn a_chat_signal_carries_the_whole_message() {
        let (mut t, socket, _) = welcomed(&["chatted"]);
        let message = "é".repeat(40);
        let out = t.handle(Event::Received {
            id: socket,
            data: Data::Text(format!(
                r#"{{"metadata":{{"message_type":"notification","subscription_type":"channel.chat.message"}},"payload":{{"event":{{"chatter_user_name":"a","message":{{"text":"{message}"}}}}}}}}"#
            )),
        });
        let carried = out.iter().find_map(|c| match c {
            Command::Signal {
                value: Value::Text(text),
                ..
            } => Some(text.clone()),
            _ => None,
        });
        assert_eq!(
            carried.as_deref(),
            Some(message.as_str()),
            "the whole message"
        );
        assert_eq!(
            t.manifest()
                .namespace
                .expect("a namespace")
                .signals
                .into_iter()
                .find(|s| s.name == "chatted")
                .map(|s| s.payload),
            Some(Shape::Text {
                max: vrc_we_sdk::TEXT_MAX
            }),
            "the manifest allows any message"
        );
    }

    /// A chat message the extension sent doesn't signal when it arrives as an
    /// event, before or after Twitch's answer. A message the user typed does,
    /// although it is from the same account.
    #[test]
    fn its_own_chat_messages_never_signal() {
        let (mut t, socket, _) = welcomed(&["chatted"]);
        let chat = |t: &mut Module, id: u64, text: &str| {
            let out = t.handle(Event::Call {
                id,
                method: "chat".into(),
                args: vec![Value::Text(text.into())],
                from: None,
            });
            request_to(&out, protocol::CHAT_URL)
        };
        let echo = |t: &mut Module, message_id: &str, text: &str| {
            let out = t.handle(Event::Received {
                id: socket,
                data: Data::Text(format!(
                    r#"{{"metadata":{{"message_type":"notification","message_id":"n-{message_id}","subscription_type":"channel.chat.message"}},"payload":{{"event":{{"message_id":"{message_id}","chatter_user_id":"1337","chatter_user_name":"streamer","message":{{"text":"{text}"}}}}}}}}"#
                )),
            });
            out.iter().any(|c| matches!(c, Command::Signal { .. }))
        };
        let answered = chat(&mut t, 1, "thanks");
        t.handle(Event::Http {
            id: answered,
            response: answer(200, r#"{"data":[{"message_id":"m1","is_sent":true}]}"#),
        });
        assert!(!echo(&mut t, "m1", "thanks"), "its echo after the answer");
        chat(&mut t, 2, "welcome");
        assert!(!echo(&mut t, "m2", "welcome"), "its echo before the answer");
        assert!(echo(&mut t, "m3", "thanks"), "the user typed it themself");
    }

    /// Two messages with the same text can arrive before Twitch has answered
    /// either.
    #[test]
    fn two_equal_messages_of_its_own_never_signal() {
        let (mut t, socket, _) = welcomed(&["chatted"]);
        let chat = |t: &mut Module, id: u64| {
            let out = t.handle(Event::Call {
                id,
                method: "chat".into(),
                args: vec![Value::Text("hi".into())],
                from: None,
            });
            request_to(&out, protocol::CHAT_URL)
        };
        let (first, second) = (chat(&mut t, 1), chat(&mut t, 2));
        let echo = |t: &mut Module, id: &str| {
            let out = t.handle(Event::Received {
                id: socket,
                data: Data::Text(format!(
                    r#"{{"metadata":{{"message_type":"notification","message_id":"n-{id}","subscription_type":"channel.chat.message"}},"payload":{{"event":{{"message_id":"{id}","chatter_user_id":"1337","message":{{"text":"hi"}}}}}}}}"#
                )),
            });
            out.iter().any(|c| matches!(c, Command::Signal { .. }))
        };
        let sent = |id: &str| {
            let body = format!(r#"{{"data":[{{"message_id":"{id}","is_sent":true}}]}}"#);
            answer(200, &body)
        };
        assert!(!echo(&mut t, "m1"));
        t.handle(Event::Http {
            id: first,
            response: sent("m1"),
        });
        assert!(!echo(&mut t, "m2"));
        t.handle(Event::Http {
            id: second,
            response: sent("m2"),
        });
        assert!(echo(&mut t, "m3"), "the user typed it themself");
    }

    /// Every message signals, even with the same text as the last one. The field
    /// is only sent when its value changes. An event that Twitch delivers twice
    /// has the same id and is ignored.
    #[test]
    fn two_identical_chat_messages_each_signal() {
        let (mut t, socket, _) = welcomed(&["chatted"]);
        let message = |envelope: &str| Event::Received {
            id: socket,
            data: Data::Text(format!(
                r#"{{"metadata":{{"message_type":"notification","message_id":"{envelope}","subscription_type":"channel.chat.message"}},"payload":{{"event":{{"message_id":"{envelope}","chatter_user_id":"42","chatter_user_name":"a","message":{{"text":"!hug"}}}}}}}}"#
            )),
        };
        let first = t.handle(message("m1"));
        let second = t.handle(message("m2"));
        let redelivered = t.handle(message("m2"));
        let signals = |out: &[Command]| {
            out.iter()
                .filter(|c| matches!(c, Command::Signal { name, .. } if name == "chatted"))
                .count()
        };
        assert_eq!(signals(&first), 1, "the first message signals");
        assert_eq!(signals(&second), 1, "the same text signals again");
        assert_eq!(
            signals(&redelivered),
            0,
            "an event that arrives twice is ignored"
        );
        assert!(
            !second
                .iter()
                .any(|c| matches!(c, Command::Field { name, .. } if name == "message")),
            "an unchanged field isn't sent"
        );
    }

    /// Pressing Connect twice asks once, and an answer to a cancelled sign-in
    /// isn't stored.
    #[test]
    fn a_device_sign_in_asks_once_and_a_cancelled_one_stays_cancelled() {
        let mut t = Module::default();
        let press = |id: &str| Event::Ui {
            page: PAGE.into(),
            event: UiEvent::Pressed { id: id.into() },
        };
        let out = t.handle(press("connect"));
        assert_eq!(
            line(&out),
            Some((Tone::Waiting, "Waiting for your approval".to_owned()))
        );
        let asked = request_to(&out, protocol::DEVICE_URL);
        let again = t.handle(press("connect"));
        assert!(requests_to(&again, protocol::DEVICE_URL).is_empty());
        let out = t.handle(Event::Http {
            id: asked,
            response: answer(
                200,
                r#"{"device_code":"dc","expires_in":1800,"interval":5,"user_code":"ABCDEFGH","verification_uri":"https://www.twitch.tv/activate?public=true&device-code=ABCDEFGH"}"#,
            ),
        });
        assert!(page(&out).is_some_and(|p| p.contains("twitch.tv/activate")));
        let pace = timer(&out, Duration::from_millis(5_000)).expect("Twitch's own pace");
        let out = fire(&mut t, pace);
        let poll = request_to(&out, protocol::TOKEN_URL);
        t.handle(press("cancel"));
        let out = t.handle(Event::Http {
            id: poll,
            response: answer(
                200,
                r#"{"access_token":"abc","refresh_token":"ref","expires_in":14400,"scope":[],"token_type":"bearer"}"#,
            ),
        });
        assert!(
            !out.iter().any(|c| matches!(c, Command::StoreSecret { .. })),
            "a late approval isn't stored: {out:?}"
        );
    }

    #[test]
    fn an_approved_sign_in_keeps_both_tokens_and_then_names_the_account() {
        let mut t = Module::default();
        let out = t.handle(Event::Ui {
            page: PAGE.into(),
            event: UiEvent::Pressed {
                id: "connect".into(),
            },
        });
        let out = t.handle(Event::Http {
            id: request_to(&out, protocol::DEVICE_URL),
            response: answer(
                200,
                r#"{"device_code":"dc","expires_in":1800,"interval":5,"user_code":"A","verification_uri":"https://www.twitch.tv/activate"}"#,
            ),
        });
        let pace = timer(&out, Duration::from_millis(5_000)).expect("Twitch's own pace");
        let out = fire(&mut t, pace);
        let out = t.handle(Event::Http {
            id: request_to(&out, protocol::TOKEN_URL),
            response: answer(
                200,
                r#"{"access_token":"abc","refresh_token":"ref","expires_in":14400,"scope":["user:read:chat"],"token_type":"bearer"}"#,
            ),
        });
        assert!(out
            .iter()
            .any(|c| matches!(c, Command::StoreSecret { slot, value }
            if slot == SECRET_AUTH && value == "Bearer abc")));
        assert!(out
            .iter()
            .any(|c| matches!(c, Command::StoreSecret { slot, value }
            if slot == SECRET_REFRESH && value == "ref")));
        assert!(
            t.cx()
                .with(|s| s.signing.is_none() && s.approve_at.is_none()),
            "the code isn't needed any more"
        );
        let beat = timer(&out, Duration::from_millis(500)).expect("a beat");
        let out = fire(&mut t, beat);
        let out = t.handle(Event::Http {
            id: request_to(&out, protocol::VALIDATE_URL),
            response: validated(&[]),
        });
        assert_eq!(line(&out), Some((Tone::Idle, "Signed in".to_owned())));
        assert!(page(&out).is_some_and(|p| p.contains("Signed in as streamer")));
    }

    /// If Twitch can't be reached the check is repeated, and it doesn't read as
    /// signed out meanwhile.
    #[test]
    fn a_check_that_cant_reach_twitch_goes_again() {
        let (mut t, check) = launched(None);
        let out = t.handle(Event::Http {
            id: check,
            response: Err("no route".into()),
        });
        assert!(timer(&out, RETRY).is_some());
        assert_eq!(login(&t), Login::Checking);
        assert_eq!(field(&out, "error"), Some(Value::Text("no route".into())));
    }

    #[test]
    fn a_spent_refresh_token_says_what_twitch_said_and_keeps_the_account() {
        let (mut t, due) = signs_in(&[]);
        let out = fire(&mut t, due);
        assert!(out
            .iter()
            .any(|c| matches!(c, Command::LoadSecret { slot } if slot == SECRET_REFRESH)));
        let out = t.handle(Event::SecretLoaded {
            slot: SECRET_REFRESH.into(),
            value: Some("spent".into()),
        });
        let out = t.handle(Event::Http {
            id: request_to(&out, protocol::TOKEN_URL),
            response: answer(
                400,
                r#"{"error":"invalid_grant","message":"Invalid refresh token"}"#,
            ),
        });
        assert_eq!(error(&t).as_deref(), Some("Invalid refresh token"));
        assert_eq!(login(&t), Login::Expired);
        assert_eq!(line(&out), Some((Tone::Bad, "Sign-in expired".to_owned())));
        assert!(page(&out).is_some_and(|p| p.contains("connect")));
    }

    /// A signed-in module that is renewing its token, and the request.
    fn renewing() -> (Module, u64) {
        let (mut t, due) = signs_in(&[]);
        fire(&mut t, due);
        let out = t.handle(Event::SecretLoaded {
            slot: SECRET_REFRESH.into(),
            value: Some("r1".into()),
        });
        let id = request_to(&out, protocol::TOKEN_URL);
        (t, id)
    }

    /// The old refresh token stops working once Twitch answers, so the new one
    /// must be stored.
    #[test]
    fn reconnect_keeps_the_token_a_renewal_under_way_brings() {
        let (mut t, id) = renewing();
        t.handle(Event::Ui {
            page: PAGE.into(),
            event: UiEvent::Pressed {
                id: "reconnect".into(),
            },
        });
        let out = t.handle(Event::Http {
            id,
            response: answer(
                200,
                r#"{"access_token":"new","refresh_token":"r2","expires_in":3600,"scope":[]}"#,
            ),
        });
        assert!(out.iter().any(
            |c| matches!(c, Command::StoreSecret { slot, value } if slot == SECRET_REFRESH && value == "r2")
        ));
        assert!(!requests_to(&out, protocol::VALIDATE_URL).is_empty());
    }

    #[test]
    fn only_a_refused_renewal_expires_the_sign_in() {
        for status in [403, 404, 429, 503] {
            let (mut t, id) = renewing();
            let out = t.handle(Event::Http {
                id,
                response: answer(status, "{}"),
            });
            assert_eq!(login(&t), Login::In, "{status}");
            assert!(timer(&out, RETRY_MAX).is_some(), "{status} goes again");
        }
        for status in [400, 401] {
            let (mut t, id) = renewing();
            t.handle(Event::Http {
                id,
                response: answer(status, "{}"),
            });
            assert_eq!(login(&t), Login::Expired, "{status}");
        }
    }

    #[test]
    fn every_failed_renewal_is_logged_and_then_the_one_that_worked() {
        let logged = |out: Vec<Command>| -> Vec<String> {
            let texts = out.into_iter().filter_map(|c| match c {
                Command::Log { text } => Some(text),
                _ => None,
            });
            texts.collect()
        };
        let (mut t, mut id) = renewing();
        for _ in 0..2 {
            let out = t.handle(Event::Http {
                id,
                response: answer(503, "{}"),
            });
            let again = timer(&out, RETRY_MAX).unwrap();
            assert_eq!(logged(out), ["the renewal failed (503)"]);
            fire(&mut t, again);
            let out = t.handle(Event::SecretLoaded {
                slot: SECRET_REFRESH.into(),
                value: Some("r1".into()),
            });
            id = request_to(&out, protocol::TOKEN_URL);
        }
        let out = t.handle(Event::Http {
            id,
            response: answer(200, r#"{"access_token":"a2"}"#),
        });
        assert_eq!(logged(out), ["Token renewed"]);
    }

    #[test]
    fn a_refresh_token_that_cant_be_read_is_no_refusal() {
        let (mut t, due) = signs_in(&[]);
        fire(&mut t, due);
        let out = t.handle(Event::SecretLoaded {
            slot: SECRET_REFRESH.into(),
            value: None,
        });
        assert_eq!(login(&t), Login::Out);
        assert!(page(&out).is_some_and(|p| p.contains("reconnect")));
    }

    #[test]
    fn an_expired_token_is_renewed_without_showing_an_error() {
        let (mut t, check) = launched(None);
        let out = t.handle(Event::Http {
            id: check,
            response: answer(401, r#"{"message":"Invalid OAuth token"}"#),
        });
        assert!(out
            .iter()
            .any(|c| matches!(c, Command::LoadSecret { slot } if slot == SECRET_REFRESH)));
        assert_eq!(error(&t), None);
    }

    #[test]
    fn clip_and_marker_are_the_helix_calls_twitch_documents() {
        let mut t = signed_in(&[]);
        let out = t.handle(Event::Call {
            id: 1,
            method: "clip".into(),
            args: vec![Value::Text("nice".into())],
            from: None,
        });
        let clip = out.iter().find_map(|c| match c {
            Command::Http {
                method, url, body, ..
            } if method == "POST" && url.contains("/clips") => Some((url.clone(), body.clone())),
            _ => None,
        });
        let (url, body) = clip.expect("a clip call");
        assert!(url.contains("broadcaster_id=1337"), "{url}");
        assert!(url.contains("title=nice"), "a query parameter: {url}");
        assert!(body.is_none());

        let out = t.handle(Event::Call {
            id: 2,
            method: "marker".into(),
            args: vec![Value::Text("redeem".into())],
            from: None,
        });
        let marker = out.iter().find_map(|c| match c {
            Command::Http {
                method,
                body: Some(Data::Text(b)),
                url,
                ..
            } if method == "POST" && url.ends_with("/streams/markers") => Some(b.clone()),
            _ => None,
        });
        let marker = marker.expect("a marker call");
        assert!(marker.contains("\"user_id\":\"1337\""), "{marker}");
        assert!(marker.contains("redeem"), "{marker}");
    }

    #[test]
    fn every_remaining_action_is_the_helix_call_twitch_documents() {
        let mut t = signed_in(&[]);

        let out = call(&mut t, 10, "announce", vec![Value::Text("hello".into())]);
        let body = helix(&out, "POST", protocol::ANNOUNCE_URL).expect("announce");
        assert!(body.contains("\"message\":\"hello\""), "{body}");
        assert!(replied(&out, 10, true));

        let out = call(&mut t, 11, "title", vec![Value::Text("A title".into())]);
        let body = helix(&out, "PATCH", protocol::CHANNELS_URL).expect("title");
        assert!(body.contains("\"title\":\"A title\""), "{body}");
        assert!(replied(&out, 11, true));

        let out = call(&mut t, 12, "commercial", vec![Value::Number(90.0)]);
        let body = helix(&out, "POST", protocol::COMMERCIAL_URL).expect("commercial");
        assert!(body.contains("\"length\":90"), "{body}");
        assert!(replied(&out, 12, true));

        let out = call(
            &mut t,
            13,
            "poll",
            vec![
                Value::Text("Shoes?".into()),
                Value::Text("Yes".into()),
                Value::Text("No".into()),
            ],
        );
        let body = helix(&out, "POST", protocol::POLLS_URL).expect("poll");
        assert!(body.contains("\"title\":\"Shoes?\""), "{body}");
        assert!(
            body.contains("\"duration\":300"),
            "five minutes unless asked: {body}"
        );
        assert!(replied(&out, 13, true));
    }

    /// Twitch counts characters, which can be up to four bytes each.
    #[test]
    fn a_text_is_measured_in_characters() {
        let mut t = signed_in(&[]);
        let mut sends = |method: &str, texts: &[String]| {
            let args = texts.iter().map(|text| text.as_str().into()).collect();
            replied(&call(&mut t, 1, method, args), 1, true)
        };
        assert!(sends("chat", &["🦊".repeat(500)]));
        assert!(!sends("chat", &["🦊".repeat(501)]));
        let poll = |title, choice| ["に".repeat(title), "は".repeat(choice), "い".into()];
        assert!(sends("poll", &poll(60, 25)));
        assert!(!sends("poll", &poll(61, 25)));
        assert!(!sends("poll", &poll(60, 26)), "no choice is left out");
    }

    #[test]
    fn actions_refuse_what_twitch_would() {
        let mut t = Module::default();

        let out = call(&mut t, 20, "announce", vec![Value::Text(String::new())]);
        assert!(replied(&out, 20, false));
        let text = error(&t).unwrap_or_default();
        assert!(text.contains("can't be empty"));
        assert!(out.contains(&Command::Log { text }));

        let out = call(&mut t, 21, "title", vec![Value::Text("x".repeat(141))]);
        assert!(replied(&out, 21, false));
        assert!(error(&t)
            .unwrap_or_default()
            .contains("up to 140 characters"));

        let out = call(&mut t, 22, "commercial", vec![Value::Number(45.0)]);
        assert!(replied(&out, 22, false));
        assert!(error(&t).unwrap_or_default().contains("30 to 180"));

        let out = call(
            &mut t,
            23,
            "poll",
            vec![Value::Text("Shoes?".into()), Value::Text("Yes".into())],
        );
        assert!(replied(&out, 23, false));
        assert!(error(&t).unwrap_or_default().contains("two choices"));

        let out = call(
            &mut t,
            24,
            "poll",
            vec![
                Value::Text("Shoes?".into()),
                Value::Text("A".into()),
                Value::Text("B".into()),
                Value::Text("C".into()),
                Value::Text("D".into()),
                Value::Text("E".into()),
                Value::Number(5.0),
            ],
        );
        assert!(replied(&out, 24, false));
        assert!(
            error(&t).unwrap_or_default().contains("15 to 1800"),
            "a poll that is too short is refused: {:?}",
            error(&t)
        );
    }

    #[test]
    fn a_poll_uses_the_seconds_it_was_given() {
        let mut t = signed_in(&[]);
        let out = call(
            &mut t,
            25,
            "poll",
            vec![
                Value::Text("Shoes?".into()),
                Value::Text("A".into()),
                Value::Text("B".into()),
                Value::Text("C".into()),
                Value::Text("D".into()),
                Value::Text("E".into()),
                Value::Number(900.0),
            ],
        );
        let body = helix(&out, "POST", protocol::POLLS_URL).expect("poll");
        assert!(body.contains("\"duration\":900"), "{body}");
        assert!(replied(&out, 25, true));
    }

    #[test]
    fn a_chat_send_needs_a_login_and_a_message() {
        let mut t = signed_in(&[]);
        let out = t.handle(Event::Call {
            id: 4,
            method: "chat".into(),
            args: vec![Value::Text("hello".into())],
            from: None,
        });
        assert!(out.iter().any(|c| matches!(
            c,
            Command::Reply {
                id: 4,
                value: Value::Bool(true)
            }
        )));
        assert!(out.iter().any(|c| matches!(c, Command::Http { method, url, body: Some(Data::Text(b)), .. }
            if method == "POST" && url == protocol::CHAT_URL && b.contains("\"sender_id\":\"1337\""))));

        let mut logged_out = Module::default();
        let out = logged_out.handle(Event::Call {
            id: 5,
            method: "chat".into(),
            args: vec![Value::Text("hello".into())],
            from: None,
        });
        assert!(out.iter().any(|c| matches!(
            c,
            Command::Reply {
                id: 5,
                value: Value::Bool(false)
            }
        )));
    }

    #[test]
    fn a_redemption_sets_its_fields() {
        let (mut t, socket, _) = welcomed(&["redeemed"]);
        let out = t.handle(Event::Received {
            id: socket,
            data: Data::Text(
                r#"{"metadata":{"message_type":"notification","subscription_type":"channel.channel_points_custom_reward_redemption.add"},"payload":{"event":{"user_name":"Cooler_User","user_input":"pogchamp","reward":{"title":"Dance","cost":100}}}}"#
                    .into(),
            ),
        });
        let field = |name: &str| {
            out.iter().find_map(|c| match c {
                Command::Field { name: n, value } if n == name => Some(value.clone()),
                _ => None,
            })
        };
        assert_eq!(field("reward"), Some(Value::Text("Dance".into())));
        assert_eq!(field("input"), Some(Value::Text("pogchamp".into())));
        assert_eq!(field("user_name"), Some(Value::Text("Cooler_User".into())));
        assert!(
            out.iter()
                .any(|c| matches!(c, Command::Signal { name, value }
                if name == "redeemed" && *value == Value::Text("Dance".into()))),
            "the signal has the reward's title"
        );
    }

    #[test]
    fn a_signal_with_a_number_sends_it() {
        let (mut t, socket, _) = welcomed(&["cheered"]);
        let out = t.handle(Event::Received {
            id: socket,
            data: Data::Text(
                r#"{"metadata":{"message_type":"notification","subscription_type":"channel.hype_train.progress"},"payload":{"event":{"level":3,"total":900,"progress":500,"goal":1000}}}"#
                    .into(),
            ),
        });
        assert!(
            out.iter()
                .any(|c| matches!(c, Command::Signal { name, value }
                if name == "hype" && *value == Value::Number(3.0))),
            "a mapping compares hype_level, hype_progress or hype_goal as numbers: {out:?}"
        );
        assert_eq!(
            t.manifest()
                .namespace
                .expect("a namespace")
                .signals
                .iter()
                .find(|s| s.name == "hype")
                .map(|s| s.payload.clone()),
            Some(Shape::Number(None)),
            "the manifest says so too"
        );
    }

    #[test]
    fn a_poll_end_carries_its_winner_and_votes() {
        let (mut t, socket, _) = welcomed(&["poll_ended"]);
        let out = t.handle(Event::Received {
            id: socket,
            data: Data::Text(
                r#"{"metadata":{"message_type":"notification","subscription_type":"channel.poll.end"},"payload":{"event":{"title":"Shoes?","status":"completed","choices":[{"title":"Yeah","votes":120},{"title":"No","votes":140}]}}}"#
                    .into(),
            ),
        });
        let field = |name: &str| {
            out.iter().find_map(|c| match c {
                Command::Field { name: n, value } if n == name => Some(value.clone()),
                _ => None,
            })
        };
        assert_eq!(field("poll_title"), Some(Value::Text("Shoes?".into())));
        assert_eq!(field("poll_status"), Some(Value::Text("completed".into())));
        assert_eq!(field("poll_winner"), Some(Value::Text("No".into())));
        assert_eq!(field("poll_votes"), Some(Value::Number(260.0)));
        assert!(
            out.iter()
                .any(|c| matches!(c, Command::Signal { name, value }
                if name == "poll_ended" && *value == Value::Text("No".into()))),
            "the signal has the winner: {out:?}"
        );
    }

    #[test]
    fn a_gift_and_the_streams_own_state_have_their_own_signals() {
        let (mut t, socket, _) = welcomed(&["gifted", "went_live"]);
        let out = t.handle(Event::Received {
            id: socket,
            data: Data::Text(
                r#"{"metadata":{"message_type":"notification","subscription_type":"channel.subscription.gift"},"payload":{"event":{"user_name":"Giver","tier":"2000","total":5}}}"#
                    .into(),
            ),
        });
        assert!(
            out.iter()
                .any(|c| matches!(c, Command::Signal { name, value }
                if name == "gifted" && *value == Value::Number(5.0))),
            "the signal has the number of gifts: {out:?}"
        );
        assert_eq!(
            field(&out, "tier"),
            Some(Value::Number(2000.0)),
            "a tier comes as text"
        );
        let out = t.handle(Event::Received {
            id: socket,
            data: Data::Text(
                r#"{"metadata":{"message_type":"notification","subscription_type":"stream.online"},"payload":{"event":{"type":"live","started_at":"2020-07-15T17:16:03Z"}}}"#
                    .into(),
            ),
        });
        let live = out.iter().find_map(|c| match c {
            Command::Field { name, value } if name == "live" => Some(value.clone()),
            _ => None,
        });
        assert_eq!(live, Some(Value::Bool(true)));
        assert!(out
            .iter()
            .any(|c| matches!(c, Command::Signal { name, .. } if name == "went_live")));
    }
}
