//! Events: what the client sends an extension.

use crate::*;

use serde::{Deserialize, Serialize};

/// Something that happened, sent to the extension. Later versions may add
/// events, so match with a wildcard arm.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum Event {
    /// The extension was loaded. This is always the first event.
    Start,
    /// Someone used a widget. `page` is the id of the page, window or modal.
    Ui { page: String, event: UiEvent },
    /// A timer ([`Command::Timer`]) fired. `at_ms` is the time on the client's
    /// clock. Compare two of them to know how much time passed.
    Timer {
        id: String,
        #[serde(default)]
        at_ms: u64,
    },
    /// The answer to [`Command::Load`]. `value` is `None` if nothing is stored.
    Loaded { key: String, value: Option<String> },
    /// The answer to [`Command::PickFile`]. `file` is `None` if the user
    /// cancelled. `error` is set if the file was too large or couldn't be read.
    Picked {
        id: u64,
        file: Option<PickedFile>,
        #[serde(default)]
        error: Option<String>,
    },
    /// The answer to [`Command::SaveFile`].
    Saved {
        id: u64,
        ok: bool,
        #[serde(default)]
        error: Option<String>,
    },
    /// The answer to [`Command::LoadSecret`]. `value` is `None` if nothing is
    /// stored, if the user switched the slot off, or if the keyring can't be
    /// read.
    SecretLoaded { slot: String, value: Option<String> },
    /// The user closed a window.
    WindowClosed { id: String },
    /// The user closed a modal.
    ModalClosed { id: String },
    /// An OSC message to an address in [`Manifest::osc_read`].
    ///
    /// The values VRChat has at the start are sent too. If more messages arrive
    /// than the extension can handle, it still gets the latest one of each
    /// address.
    Osc(OscMessage),
    /// The fields and signals that enabled mappings and running scripts use
    /// right now. Sent at the start and whenever they change. Use it to
    /// subscribe only to what is needed.
    Watched {
        #[serde(default)]
        fields: Vec<String>,
        #[serde(default)]
        signals: Vec<String>,
    },
    /// A line of VRChat's log that starts with one of
    /// [`Manifest::log_prefixes`], without its time and level. Lines are cut at
    /// [`LOG_LINE_MAX`] bytes. Lines written before the client started aren't
    /// sent.
    Log { line: String },
    /// The answer to [`Command::Http`].
    Http {
        id: u64,
        response: Result<HttpResponse, String>,
    },
    /// Connection `id` is open, or listener `id` is listening. `answer` is the
    /// server's response, for a WebSocket or an HTTP request.
    Opened {
        id: u64,
        #[serde(default)]
        answer: Option<Answer>,
        /// The SHA-256 of the server's certificate, in hex.
        #[serde(default)]
        certificate: Option<String>,
    },
    /// Connection `id` received data. If the extension falls behind, the client
    /// reads the connection more slowly, so nothing is lost.
    Received { id: u64, data: Data },
    /// Connection `id` closed or couldn't be opened, or listener `id` stopped.
    /// `error` is `None` if either end closed it normally. `close` is the code
    /// and reason a WebSocket was closed with.
    Closed {
        id: u64,
        error: Option<String>,
        #[serde(default)]
        close: Option<WsClose>,
    },
    /// TCP listener `listener` accepted a connection from `from`
    /// (`address:port`). The connection is open as `id`, which has
    /// [`ACCEPTED_ID`] set. `protocol` is the WebSocket subprotocol agreed on.
    Accepted {
        listener: u64,
        id: u64,
        from: String,
        #[serde(default)]
        protocol: Option<String>,
    },
    /// Every device the user has picked, oldest first. They may be switched
    /// off or out of reach. Sent at the start and whenever the list changes, if
    /// the manifest has a grant for devices.
    Devices { list: Vec<Device> },
    /// The answer to [`Command::PickDevices`]: the ids of the devices picked,
    /// or an empty list. [`Event::Devices`] with the new list comes first.
    DevicesPicked { id: u64, devices: Vec<String> },
    /// The answer to [`Command::LocateDevice`].
    DeviceLocated {
        device: String,
        at: Result<DeviceAt, String>,
    },
    /// News from the Bluetooth device open as `id`.
    Bluetooth { id: u64, event: crate::BtEvent },
    /// UDP listener `id` received a datagram from `from` (`address:port`).
    /// Answer with [`Command::SendTo`].
    Datagram { id: u64, from: String, data: Data },
    /// A script or a page sets a writable field. The value has been checked
    /// against the field's shape. Send [`Command::Field`] to accept it.
    Write { field: String, value: Value },
    /// A script calls a method. The arguments have been checked against the
    /// method's parameters. Answer with [`Command::Reply`].
    ///
    /// `from` is the contact who called it, if the manifest has
    /// [`Manifest::contacts`].
    Call {
        id: u64,
        method: String,
        args: Vec<Value>,
        #[serde(default)]
        from: Option<Contact>,
    },
    /// The contacts the user is controlling right now. Sent at the start and
    /// whenever they change, if the manifest has [`Manifest::contacts`].
    Contacts { list: Vec<Contact> },
    /// The client's language, such as `en`, `de` or `zh-cn`. Sent at the start
    /// and whenever it changes.
    Language { code: String },
    /// The world, instance, avatar and players. Sent at the start and whenever
    /// they change, if the manifest has [`Manifest::game`].
    Game(Game),
    /// The answer to [`Command::Fire`]. It is none if the contact refused the
    /// call, doesn't have this extension, or disconnected.
    Fired { id: u64, value: Value },
    /// The script that made call `id` stopped waiting. Undo what the call did.
    /// No reply is needed.
    Cancel { id: u64 },
    /// An action needs the data of item `key` in list `list`. Answer with
    /// [`Command::Resolved`].
    Resolve { id: u64, list: String, key: String },
    /// The user received a mapping that uses an item from someone else's copy
    /// of this extension. Save `data` in list `list`, or reuse an item that has
    /// the same data, and answer with [`Command::Imported`]. [`unique_label`]
    /// turns `label` into one that is free.
    Import {
        id: u64,
        list: String,
        label: String,
        data: Value,
    },
}

/// A file the user picked.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PickedFile {
    pub name: String,
    pub data: Data,
}

/// What the client knows about the running game.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Game {
    pub in_instance: bool,
    /// The world's id (`wrld_…`).
    pub world: Option<String>,
    pub kind: Option<GameKind>,
    /// The group's id (`grp_…`), in a group instance.
    pub group: Option<String>,
    /// Whether the instance is age gated. From boundary 10.
    #[serde(default)]
    pub age_gate: Option<bool>,
    /// The id of the avatar worn (`avtr_…`).
    pub avatar: Option<String>,
    /// The id of the profile in use.
    pub profile: Option<String>,
    /// Everyone in the instance, the user included. Empty unless the manifest
    /// has [`Manifest::players`].
    pub players: Vec<String>,
    /// The user's display name, if known.
    pub self_player: Option<String>,
}

/// The kind of an instance.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum GameKind {
    Public,
    FriendsPlus,
    Friends,
    InvitePlus,
    Invite,
    /// A group instance for the group's members.
    Group,
    /// A group instance that friends of members can join. From boundary 9.
    GroupPlus,
    /// A group instance that anyone can join. From boundary 9.
    GroupPublic,
}
