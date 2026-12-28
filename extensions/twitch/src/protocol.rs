//! Twitch's URLs, requests and messages.

use serde_json::{json, Value};

/// Checks a token. The answer names its account and permissions, and says how
/// long it lasts.
pub const VALIDATE_URL: &str = "https://id.twitch.tv/oauth2/validate";
/// Starts a sign-in. The answer has a link with the code already in it.
pub const DEVICE_URL: &str = "https://id.twitch.tv/oauth2/device";
pub const TOKEN_URL: &str = "https://id.twitch.tv/oauth2/token";
pub const SUBSCRIPTIONS_URL: &str = "https://api.twitch.tv/helix/eventsub/subscriptions";
pub const CHAT_URL: &str = "https://api.twitch.tv/helix/chat/messages";
pub const CLIP_URL: &str = "https://api.twitch.tv/helix/clips";
pub const MARKER_URL: &str = "https://api.twitch.tv/helix/streams/markers";
pub const ANNOUNCE_URL: &str = "https://api.twitch.tv/helix/chat/announcements";
pub const CHANNELS_URL: &str = "https://api.twitch.tv/helix/channels";
pub const COMMERCIAL_URL: &str = "https://api.twitch.tv/helix/channels/commercial";
pub const POLLS_URL: &str = "https://api.twitch.tv/helix/polls";
pub const STREAMS_URL: &str = "https://api.twitch.tv/helix/streams";

/// The length of a clip. This is Twitch's default.
pub const CLIP_SECONDS: f32 = 30.0;

/// The longest title of a stream or a clip, or description of a marker, in
/// characters.
pub const TITLE_MAX: usize = 140;

/// The longest title of a poll, and of one of its choices, in characters.
pub const POLL_TITLE_MAX: usize = 60;
pub const CHOICE_MAX: usize = 25;

/// The EventSub WebSocket. Twitch sends something at least every 30 seconds.
pub const WS_URL: &str = "wss://eventsub.wss.twitch.tv/ws?keepalive_timeout_seconds=30";

/// The longest chat message or announcement, in characters.
pub const CHAT_MAX: usize = 500;

/// The kinds of event. Each needs one permission. With it, subscriptions are
/// free. Without it, each costs 2 of a budget of 10.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Group {
    Redeems,
    Chat,
    Subs,
    Cheer,
    Raid,
    Hype,
    Follow,
    Live,
    Poll,
}

/// Every group, in the order of the page.
pub const GROUPS: [Group; 9] = [
    Group::Redeems,
    Group::Chat,
    Group::Subs,
    Group::Cheer,
    Group::Raid,
    Group::Hype,
    Group::Follow,
    Group::Live,
    Group::Poll,
];

impl Group {
    /// The signals its events are sent as.
    pub fn signals(self) -> &'static [&'static str] {
        match self {
            Self::Redeems => &["redeemed"],
            Self::Chat => &["chatted"],
            Self::Subs => &["subscribed", "gifted"],
            Self::Cheer => &["cheered"],
            Self::Raid => &["raided"],
            Self::Hype => &["hype"],
            Self::Follow => &["followed"],
            Self::Live => &["went_live", "went_offline"],
            Self::Poll => &["polled", "poll_ended"],
        }
    }

    /// The permission it needs.
    pub fn scope(self) -> Option<&'static str> {
        match self {
            Self::Redeems => Some("channel:read:redemptions"),
            Self::Chat => Some("user:read:chat"),
            Self::Subs => Some("channel:read:subscriptions"),
            Self::Cheer => Some("bits:read"),
            Self::Raid => None,
            Self::Hype => Some("channel:read:hype_train"),
            Self::Follow => Some("moderator:read:followers"),
            // Anyone can see when a stream goes live.
            Self::Live => None,
            Self::Poll => Some("channel:read:polls"),
        }
    }

    /// The EventSub subscriptions it needs for `user`: type, version and
    /// condition.
    pub fn subscriptions(self, user: &str) -> Vec<(&'static str, u32, Value)> {
        let broadcaster = json!({ "broadcaster_user_id": user });
        match self {
            Self::Redeems => vec![(
                "channel.channel_points_custom_reward_redemption.add",
                1,
                broadcaster,
            )],
            Self::Chat => vec![(
                "channel.chat.message",
                1,
                json!({ "broadcaster_user_id": user, "user_id": user }),
            )],
            Self::Subs => vec![
                ("channel.subscribe", 1, broadcaster.clone()),
                ("channel.subscription.message", 1, broadcaster.clone()),
                ("channel.subscription.gift", 1, broadcaster),
            ],
            Self::Cheer => vec![("channel.cheer", 1, broadcaster)],
            Self::Raid => vec![("channel.raid", 1, json!({ "to_broadcaster_user_id": user }))],
            Self::Hype => vec![
                ("channel.hype_train.begin", 2, broadcaster.clone()),
                ("channel.hype_train.progress", 2, broadcaster.clone()),
                ("channel.hype_train.end", 2, broadcaster),
            ],
            // Twitch wants the channel and a moderator. The channel's owner
            // is both.
            Self::Follow => vec![(
                "channel.follow",
                2,
                json!({ "broadcaster_user_id": user, "moderator_user_id": user }),
            )],
            Self::Live => vec![
                ("stream.online", 1, broadcaster.clone()),
                ("stream.offline", 1, broadcaster),
            ],
            Self::Poll => vec![
                ("channel.poll.begin", 1, broadcaster.clone()),
                ("channel.poll.progress", 1, broadcaster.clone()),
                ("channel.poll.end", 1, broadcaster),
            ],
        }
    }
}

/// A user token. `refresh` is `None` if Twitch didn't send a new one, and the
/// old one stays valid.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Token {
    pub access: String,
    pub refresh: Option<String>,
    pub expires_ms: u64,
    pub scopes: Vec<String>,
}

/// What a token is for.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Identity {
    pub id: String,
    pub login: String,
    pub client_id: String,
    pub scopes: Vec<String>,
    /// How long the token still lasts.
    pub expires_ms: u64,
}

/// A sign-in that waits for approval.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceCode {
    /// The code to ask Twitch with. People don't see it.
    pub code: String,
    /// Where to approve it.
    pub link: String,
    /// How often Twitch allows asking.
    pub interval_ms: u32,
    pub expires_ms: u32,
}

/// The body that starts a sign-in.
pub fn device_body(client_id: &str, scopes: &str) -> String {
    form(&[("client_id", client_id), ("scopes", scopes)])
}

/// The body that asks whether a sign-in was approved.
pub fn device_token_body(client_id: &str, scopes: &str, device_code: &str) -> String {
    form(&[
        ("client_id", client_id),
        ("scopes", scopes),
        ("device_code", device_code),
        ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
    ])
}

/// Reads the answer that starts a sign-in.
pub fn parse_device(body: &Value) -> Result<DeviceCode, String> {
    let ms = |key: &str, default: u64| {
        let seconds = body[key].as_u64().unwrap_or(default);
        u32::try_from(seconds.saturating_mul(1000)).unwrap_or(u32::MAX)
    };
    Ok(DeviceCode {
        code: required(body, "device_code")?,
        link: required(body, "verification_uri")?,
        interval_ms: ms("interval", 5),
        expires_ms: ms("expires_in", 1800),
    })
}

/// The body that renews a token. A public client needs no secret.
pub fn refresh_body(client_id: &str, refresh: &str) -> String {
    form(&[
        ("client_id", client_id),
        ("grant_type", "refresh_token"),
        ("refresh_token", refresh),
    ])
}

/// Asks whether a channel is live.
pub fn streams_url(broadcaster: &str) -> String {
    format!("{STREAMS_URL}?user_id={}", encode(broadcaster))
}

/// Whether the channel is live. Twitch lists live streams only.
pub fn parse_stream_live(body: &Value) -> bool {
    body.get("data")
        .and_then(Value::as_array)
        .is_some_and(|streams| !streams.is_empty())
}

/// Changes a channel's details.
pub fn channel_url(broadcaster: &str) -> String {
    format!("{CHANNELS_URL}?broadcaster_id={}", encode(broadcaster))
}

pub fn announce_body(broadcaster: &str, moderator: &str, message: &str) -> String {
    json!({
        "broadcaster_id": broadcaster,
        "moderator_id": moderator,
        "message": message,
    })
    .to_string()
}

pub fn title_body(title: &str) -> String {
    json!({ "title": title }).to_string()
}

pub fn commercial_body(broadcaster: &str, seconds: u64) -> String {
    json!({ "broadcaster_id": broadcaster, "length": seconds }).to_string()
}

pub fn poll_body(broadcaster: &str, title: &str, choices: &[&str], seconds: u64) -> String {
    json!({
        "broadcaster_id": broadcaster,
        "title": title,
        "choices": choices
            .iter()
            .map(|c| json!({ "title": c }))
            .collect::<Vec<_>>(),
        "duration": seconds,
    })
    .to_string()
}

pub fn chat_body(broadcaster: &str, sender: &str, message: &str) -> String {
    json!({
        "broadcaster_id": broadcaster,
        "sender_id": sender,
        "message": message,
    })
    .to_string()
}

/// Creates a clip. Its arguments go in the URL.
pub fn clip_url(broadcaster: &str, title: &str) -> String {
    let mut url = format!(
        "{CLIP_URL}?broadcaster_id={}&duration={CLIP_SECONDS}",
        encode(broadcaster)
    );
    if !title.is_empty() {
        url.push_str(&format!("&title={}", encode(title)));
    }
    url
}

/// `user` must be the account of the token.
pub fn marker_body(user: &str, description: &str) -> String {
    let mut body = json!({ "user_id": user });
    if !description.is_empty() {
        body["description"] = json!(description);
    }
    body.to_string()
}

/// Encodes `pairs` as a form.
fn form(pairs: &[(&str, &str)]) -> String {
    pairs
        .iter()
        .map(|(k, v)| format!("{}={}", encode(k), encode(v)))
        .collect::<Vec<_>>()
        .join("&")
}

fn encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// The text at `key`, or an error that names it.
fn required(body: &Value, key: &str) -> Result<String, String> {
    let text = body[key].as_str().map(str::to_owned);
    text.ok_or_else(|| format!("{key} missing"))
}

/// The permissions at `key`.
fn scopes(body: &Value, key: &str) -> Vec<String> {
    let scopes = body[key].as_array().into_iter().flatten();
    scopes
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect()
}

/// How long a token lasts, or an hour if the answer doesn't say.
fn lasts_ms(body: &Value) -> u64 {
    let seconds = body["expires_in"].as_u64().unwrap_or(3600);
    seconds.saturating_mul(1000)
}

/// Reads a token.
pub fn parse_token(body: &Value) -> Result<Token, String> {
    Ok(Token {
        access: required(body, "access_token")?,
        refresh: body["refresh_token"].as_str().map(str::to_owned),
        expires_ms: lasts_ms(body),
        scopes: scopes(body, "scope"),
    })
}

/// Reads the answer to a token check.
pub fn parse_validate(body: &Value) -> Result<Identity, String> {
    Ok(Identity {
        id: required(body, "user_id")?,
        login: required(body, "login")?,
        client_id: required(body, "client_id")?,
        expires_ms: lasts_ms(body),
        scopes: scopes(body, "scopes"),
    })
}

/// The id of the message that was sent, or `None` if Twitch dropped it.
pub fn parse_sent_chat(body: &Value) -> Option<String> {
    let sent = &body["data"][0];
    let id = sent["message_id"].as_str().map(str::to_owned);
    id.filter(|_| sent["is_sent"] == true)
}

/// Twitch's reason for refusing a request.
pub fn parse_error(body: &Value) -> Option<String> {
    let why = body["message"].as_str().or_else(|| body["error"].as_str());
    why.map(str::to_owned)
}

/// An EventSub message.
#[derive(Debug, Clone, PartialEq)]
pub enum Frame {
    Welcome {
        session: String,
        keepalive_ms: u64,
    },
    Keepalive,
    Notification {
        id: String,
        kind: String,
        event: Value,
    },
    Reconnect {
        url: String,
    },
    Revocation {
        kind: String,
        status: String,
    },
    Other(String),
}

/// Reads an EventSub message.
pub fn parse_frame(message: &str) -> Result<Frame, String> {
    let mut frame: Value = serde_json::from_str(message).map_err(|e| e.to_string())?;
    let event = frame["payload"]["event"].take();
    let (metadata, payload) = (&frame["metadata"], &frame["payload"]);
    let (session, subscription) = (&payload["session"], &payload["subscription"]);
    Ok(
        match metadata["message_type"].as_str().unwrap_or_default() {
            "session_welcome" => Frame::Welcome {
                session: required(session, "id")?,
                keepalive_ms: session["keepalive_timeout_seconds"].as_u64().unwrap_or(10) * 1000,
            },
            "session_keepalive" => Frame::Keepalive,
            "session_reconnect" => Frame::Reconnect {
                url: required(session, "reconnect_url")?,
            },
            "revocation" => Frame::Revocation {
                kind: text(subscription, "type"),
                status: text(subscription, "status"),
            },
            "notification" => Frame::Notification {
                id: text(metadata, "message_id"),
                kind: text(metadata, "subscription_type"),
                event,
            },
            other => Frame::Other(other.to_owned()),
        },
    )
}

/// An event, as the fields show it. What it doesn't have is empty or 0.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Fact {
    /// The type of its subscription.
    pub kind: String,
    /// The id of a chat message, and of its sender.
    pub id: String,
    pub user_id: String,
    pub user: String,
    pub message: String,
    pub reward: String,
    pub input: String,
    pub bits: f64,
    pub tier: f64,
    pub months: f64,
    pub viewers: f64,
    pub level: f64,
    pub progress: f64,
    pub goal: f64,
    /// How many subs were gifted.
    pub gifts: f64,
    /// A poll's title, status, leading choice and number of votes.
    pub title: String,
    pub status: String,
    pub winner: String,
    pub votes: f64,
}

fn text(event: &Value, key: &str) -> String {
    event[key].as_str().unwrap_or_default().to_owned()
}

/// `text` without the blanks and invisible characters at its end. Some chat
/// apps add them to every second equal message, so Twitch doesn't refuse it as
/// a repeat.
pub fn typed(text: &str) -> &str {
    text.trim_end_matches(|c: char| {
        c.is_whitespace()
            || matches!(c, '\u{34f}' | '\u{200b}'..='\u{200d}' | '\u{2060}'..='\u{206f}')
            || matches!(c, '\u{feff}' | '\u{e0000}')
    })
}

/// A number that Twitch sends as a number or as text.
fn number(event: &Value, key: &str) -> f64 {
    let value = &event[key];
    value
        .as_f64()
        .or_else(|| value.as_str()?.parse().ok())
        .unwrap_or_default()
}

/// Reads an event. Returns `None` for a type this version doesn't know.
pub fn decode(kind: &str, event: &Value) -> Option<Fact> {
    let mut fact = Fact {
        kind: kind.to_owned(),
        ..Fact::default()
    };
    match kind {
        "channel.chat.message" => {
            fact.id = text(event, "message_id");
            fact.user_id = text(event, "chatter_user_id");
            fact.user = text(event, "chatter_user_name");
            fact.message = typed(&text(&event["message"], "text")).to_owned();
            fact.bits = number(&event["cheer"], "bits");
            fact.reward = text(event, "channel_points_custom_reward_id");
        }
        "channel.channel_points_custom_reward_redemption.add" => {
            fact.user = text(event, "user_name");
            fact.input = typed(&text(event, "user_input")).to_owned();
            fact.reward = text(&event["reward"], "title");
        }
        "channel.subscribe" => {
            fact.user = text(event, "user_name");
            fact.tier = number(event, "tier");
        }
        "channel.subscription.message" => {
            fact.user = text(event, "user_name");
            fact.tier = number(event, "tier");
            fact.months = number(event, "cumulative_months");
            fact.message = typed(&text(&event["message"], "text")).to_owned();
        }
        "channel.subscription.gift" => {
            fact.user = text(event, "user_name");
            fact.tier = number(event, "tier");
            fact.gifts = number(event, "total");
        }
        "channel.cheer" => {
            fact.user = text(event, "user_name");
            fact.bits = number(event, "bits");
            fact.message = typed(&text(event, "message")).to_owned();
        }
        "channel.raid" => {
            fact.user = text(event, "from_broadcaster_user_name");
            fact.viewers = number(event, "viewers");
        }
        "channel.follow" => {
            fact.user = text(event, "user_name");
        }
        "channel.hype_train.begin" | "channel.hype_train.progress" | "channel.hype_train.end" => {
            fact.level = number(event, "level");
            fact.progress = number(event, "progress");
            fact.goal = number(event, "goal");
            // Version 2 renamed the total.
            fact.bits = number(event, "total");
        }
        "stream.online" | "stream.offline" => {}
        "channel.poll.begin" | "channel.poll.progress" | "channel.poll.end" => {
            fact.title = text(event, "title");
            fact.status = text(event, "status");
            // The first of the choices with the most votes.
            let mut most = -1.0;
            for choice in event["choices"].as_array().into_iter().flatten() {
                let votes = number(choice, "votes");
                fact.votes += votes;
                if votes > most {
                    most = votes;
                    fact.winner = text(choice, "title");
                }
            }
        }
        _ => return None,
    }
    Some(fact)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_token_check_names_the_client_the_account_and_the_scopes() {
        let identity = parse_validate(&json!({
            "client_id": "wbmytr93xzw8zbg0p1izqyzzc5mbiz",
            "login": "cool_user",
            "scopes": ["user:read:chat", "channel:manage:broadcast"],
            "user_id": "1337",
            "expires_in": 3600
        }))
        .expect("what validate says");
        assert_eq!(identity.id, "1337");
        assert_eq!(identity.login, "cool_user");
        assert_eq!(identity.client_id, "wbmytr93xzw8zbg0p1izqyzzc5mbiz");
        assert_eq!(identity.scopes.len(), 2);

        let missing = parse_validate(&json!({ "login": "cool_user" }));
        assert!(missing.is_err(), "the client id is required");
    }

    #[test]
    fn a_renewed_token_reads_its_life_and_scopes() {
        let token = parse_token(&json!({
            "access_token": "a",
            "refresh_token": "r",
            "expires_in": 14124,
            "scope": ["user:read:chat"],
            "token_type": "bearer"
        }))
        .expect("a token");
        assert_eq!(token.expires_ms, 14_124_000);
        assert_eq!(token.scopes, ["user:read:chat"]);
    }

    #[test]
    fn the_subscriptions_follow_the_documented_conditions() {
        let chat = Group::Chat.subscriptions("1337");
        assert_eq!(chat[0].0, "channel.chat.message");
        assert_eq!(
            chat[0].2,
            json!({ "broadcaster_user_id": "1337", "user_id": "1337" })
        );
        let follow = Group::Follow.subscriptions("1337");
        assert_eq!(follow[0].1, 2, "follow is version 2");
        assert_eq!(
            follow[0].2,
            json!({ "broadcaster_user_id": "1337", "moderator_user_id": "1337" })
        );
        assert_eq!(
            Group::Raid.subscriptions("1337")[0].2["to_broadcaster_user_id"],
            "1337"
        );
        assert_eq!(
            Group::Subs.subscriptions("1337").len(),
            3,
            "subscribe, resubscribe and gift"
        );
        assert_eq!(Group::Hype.subscriptions("1337").len(), 3);
        for (kind, version, _) in Group::Hype.subscriptions("1337") {
            assert_eq!(version, 2, "{kind} is version 2");
        }
    }

    #[test]
    fn eventsub_frames_read_by_message_type() {
        let welcome = parse_frame(
            r#"{"metadata":{"message_type":"session_welcome"},"payload":{"session":{"id":"s1","keepalive_timeout_seconds":10}}}"#,
        )
        .expect("welcome");
        assert_eq!(
            welcome,
            Frame::Welcome {
                session: "s1".into(),
                keepalive_ms: 10_000
            }
        );
        assert_eq!(
            parse_frame(r#"{"metadata":{"message_type":"session_keepalive"},"payload":{}}"#),
            Ok(Frame::Keepalive)
        );
        let reconnect = parse_frame(
            r#"{"metadata":{"message_type":"session_reconnect"},"payload":{"session":{"reconnect_url":"wss://x/ws"}}}"#,
        )
        .expect("reconnect");
        assert_eq!(
            reconnect,
            Frame::Reconnect {
                url: "wss://x/ws".into()
            }
        );
    }

    #[test]
    fn a_redemption_carries_the_reward_and_what_the_viewer_typed() {
        let event = json!({
            "id": "17fa2df1",
            "broadcaster_user_id": "1337",
            "user_id": "9001",
            "user_login": "cooler_user",
            "user_name": "Cooler_User",
            "user_input": "pogchamp",
            "status": "unfulfilled",
            "reward": { "id": "92af", "title": "Dance", "cost": 100, "prompt": "" },
            "redeemed_at": "2020-07-15T17:16:03.17106713Z"
        });
        let fact = decode(
            "channel.channel_points_custom_reward_redemption.add",
            &event,
        )
        .unwrap();
        assert_eq!(fact.user, "Cooler_User");
        assert_eq!(fact.reward, "Dance");
        assert_eq!(fact.input, "pogchamp");
    }

    #[test]
    fn a_hype_train_reads_v2s_shape() {
        let event = json!({
            "id": "1b0A",
            "level": 2,
            "total": 137,
            "progress": 137,
            "goal": 500,
            "top_contributions": [],
            "shared_train_participants": null,
            "is_shared_train": false,
            "started_at": "2020-07-15T17:16:03.17106713Z",
            "expires_at": "2020-07-15T17:16:11.17106713Z",
            "type": "regular"
        });
        let fact = decode("channel.hype_train.progress", &event).unwrap();
        assert_eq!(fact.level, 2.0);
        assert_eq!(fact.progress, 137.0);
        assert_eq!(fact.goal, 500.0);
        assert_eq!(fact.bits, 137.0, "the running total");
        assert!(
            decode("channel.shield_mode.begin", &event).is_none(),
            "an unknown event is ignored"
        );
    }

    #[test]
    fn invisible_endings_of_what_a_viewer_typed_are_left_out() {
        let said = |text: &str| {
            let event = json!({ "message": { "text": text } });
            decode("channel.chat.message", &event).unwrap().message
        };
        for end in ["", " \u{e0000}", " \u{34f}", "\u{206d}", " \u{200b} "] {
            assert_eq!(said(&format!("test me{end}")), "test me", "{end:?}");
        }
        // Emoji can end with characters that have no shape of their own.
        for emoji in ["❤\u{fe0f}", "🏴\u{e0067}\u{e0062}\u{e007f}"] {
            assert_eq!(said(emoji), emoji);
        }
    }

    #[test]
    fn a_chat_message_reads_its_text_and_cheer() {
        let event = json!({
            "broadcaster_user_id": "1971641",
            "chatter_user_id": "4145994",
            "chatter_user_login": "viewer32",
            "chatter_user_name": "viewer32",
            "message_id": "cc10",
            "message": { "text": "Hi chat", "fragments": [] },
            "color": "#00FF7F",
            "badges": [],
            "message_type": "text",
            "cheer": { "bits": 50 },
            "reply": null,
            "channel_points_custom_reward_id": null
        });
        let fact = decode("channel.chat.message", &event).unwrap();
        assert_eq!(fact.user, "viewer32");
        assert_eq!(fact.message, "Hi chat");
        assert_eq!(fact.bits, 50.0);
        assert_eq!(fact.reward, "", "a null reward id is empty, not \"null\"");
    }

    #[test]
    fn a_chat_send_is_the_body_twitch_documents() {
        let body: Value = serde_json::from_str(&chat_body("1337", "9001", "hello")).expect("json");
        assert_eq!(body["broadcaster_id"], "1337");
        assert_eq!(body["sender_id"], "9001");
        assert_eq!(body["message"], "hello");
        assert_eq!(CHAT_MAX, 500);
    }
}
