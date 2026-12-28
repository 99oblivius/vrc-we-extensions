//! The manifest.

use vrc_we_sdk::{
    from_cargo, Action, Condition, Field, Icon, Manifest, Method, Namespace, NetGrant, Page, Param,
    Shape, Signal, Terms, TEXT_MAX,
};

use crate::page::LOGO;
use crate::protocol::{CHAT_MAX, CHOICE_MAX, GROUPS, POLL_TITLE_MAX, TITLE_MAX};
use crate::{PAGE, SECRET_AUTH, SECRET_REFRESH};

/// Twitch's Glitch logo in one color. The client draws it in the theme's color.
const LOGO_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M11.571 4.714h1.715v5.143H11.57zm4.715 0H18v5.143h-1.714zM6 0L1.714 4.286v15.428h5.143V24l4.286-4.286h3.428L22.286 12V0zm14.571 11.143l-3.428 3.428h-3.429l-3 3v-3H6.857V1.714h13.714Z"/></svg>"#;

pub(crate) fn build() -> Manifest {
    Manifest {
        namespace: Some(Namespace {
            name: "TWITCH".into(),
            fields: fields(),
            methods: methods(),
            signals: signals(),
        }),
        pages: vec![Page::new(PAGE, "Twitch")],
        actions: vec![
            Action::call("Send to Twitch chat", "chat"),
            Action::call("Clip the last 30 seconds", "clip"),
            Action::call("Mark this moment", "marker"),
            Action::call("Announce in chat", "announce"),
            Action::call("Set the stream title", "title"),
            Action::call("Run a commercial", "commercial"),
            Action::call("Start a poll", "poll"),
        ],
        conditions: vec![
            Condition::new("Connected", "connected"),
            Condition::new("Bits", "bits"),
            Condition::new("Hype level", "hype_level"),
            Condition::new("Raid viewers", "viewers"),
            Condition::new("Subscription tier", "tier"),
            Condition::new("Months subscribed", "months"),
            Condition::new("Poll votes", "poll_votes"),
            Condition::new("The stream is live", "live"),
        ],
        secrets: vec![SECRET_AUTH.into(), SECRET_REFRESH.into()],
        network: vec![
            NetGrant::domain("id.twitch.tv", 443),
            NetGrant::domain("api.twitch.tv", 443),
            NetGrant::domain("eventsub.wss.twitch.tv", 443),
        ],
        icons: vec![Icon::new(LOGO, LOGO_SVG)],
        terms: Some(Terms {
            label: "Twitch terms of service".into(),
            url: "https://www.twitch.tv/p/legal/terms-of-service/".into(),
            ..Terms::default()
        }),
        status: true,
        docs: include_str!("docs.md").into(),
        ..from_cargo!()
    }
}

fn fields() -> Vec<Field> {
    let text = Shape::text;
    let field = |name: &str, shape, summary: &str| Field::new(name, shape).summary(summary);
    vec![
        field(
            "connected",
            Shape::Bool,
            "True while signed in and hearing your channel",
        ),
        field("user", text(64), "Your own login, once you sign in"),
        field("event", text(64), "Latest event's type, like channel.cheer"),
        field(
            "user_name",
            text(128),
            "Display name of who caused the latest event",
        ),
        field(
            "message",
            text(TEXT_MAX),
            "Chat, cheer or resub text of the latest event",
        ),
        field(
            "reward",
            text(256),
            "Title of the reward the latest event redeemed",
        ),
        field("input", text(1_024), "What the viewer typed when redeeming"),
        field("error", text(1_024), "The latest problem, empty when none"),
        field(
            "bits",
            Shape::number(),
            "Bits cheered, or the hype train's total",
        ),
        field(
            "tier",
            Shape::number(),
            "Tier of the latest sub: 1000, 2000 or 3000",
        ),
        field(
            "months",
            Shape::number(),
            "Total months the latest resubscriber has",
        ),
        field(
            "viewers",
            Shape::number(),
            "Viewers the latest raid brought",
        ),
        field(
            "hype_level",
            Shape::number(),
            "The hype train's current level",
        ),
        field(
            "hype_progress",
            Shape::number(),
            "Points the hype train has toward its level",
        ),
        field(
            "hype_goal",
            Shape::number(),
            "Points the hype train's level needs",
        ),
        field("live", Shape::Bool, "True while your stream is live"),
        field("poll_title", text(256), "The latest poll's question"),
        field(
            "poll_status",
            text(32),
            "The latest poll's state, like active",
        ),
        field(
            "poll_winner",
            text(256),
            "Choice with the most votes in the latest poll",
        ),
        field(
            "poll_votes",
            Shape::number(),
            "Votes cast in the latest poll, all choices",
        ),
    ]
}

fn methods() -> Vec<Method> {
    // A character is up to 4 bytes.
    let text = |name: &str, max: usize| Param::new(name, Shape::text(max * 4));
    let seconds = || Param::new("seconds", Shape::number()).optional();
    let method =
        |name: &str, summary: &str| Method::new(name).returns(Shape::Bool).summary(summary);
    vec![
        method("chat", "Sends a message to the channel's chat").param(text("message", CHAT_MAX)),
        method("clip", "Clips the last 30 seconds of the stream")
            .param(text("title", TITLE_MAX).optional()),
        method("marker", "Marks this moment in the stream")
            .param(text("description", TITLE_MAX).optional()),
        method("announce", "Posts an announcement in chat").param(text("message", CHAT_MAX)),
        method("title", "Sets the stream title").param(text("title", TITLE_MAX)),
        method("commercial", "Runs a commercial, 60 seconds unless given").param(seconds()),
        method("poll", "Starts a poll of two to five choices")
            .param(text("title", POLL_TITLE_MAX))
            .param(text("first", CHOICE_MAX))
            .param(text("second", CHOICE_MAX))
            .param(text("third", CHOICE_MAX).optional())
            .param(text("fourth", CHOICE_MAX).optional())
            .param(text("fifth", CHOICE_MAX).optional())
            .param(seconds()),
    ]
}

fn signals() -> Vec<Signal> {
    let signal = |name: &str, shape| Signal::new(name, signal_label(name)).payload(shape);
    GROUPS
        .into_iter()
        .flat_map(|g| {
            g.signals()
                .iter()
                .map(move |s| signal(s, g.payload_shape(s)))
        })
        .collect()
}

fn signal_label(signal: &str) -> &'static str {
    match signal {
        "redeemed" => "A channel point redemption",
        "chatted" => "A chat message",
        "subscribed" => "A subscription",
        "gifted" => "Gifted subs",
        "cheered" => "A cheer",
        "raided" => "A raid",
        "hype" => "The hype train",
        "followed" => "A follow",
        "went_live" => "The stream went live",
        "went_offline" => "The stream went offline",
        "polled" => "A poll",
        "poll_ended" => "A poll ended",
        _ => "An event",
    }
}
