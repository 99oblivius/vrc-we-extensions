//! Commands: what an extension can ask the client to do.

use crate::*;

use serde::{Deserialize, Serialize};

/// A request to the client.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Command {
    /// Sends an OSC message to VRChat, to an address in
    /// [`Manifest::osc_write`].
    Osc(OscMessage),
    /// Sets a field of the namespace. Scripts read the new value, and triggers
    /// on a change fire. A field that was never set reads as none.
    Field { name: String, value: Value },
    /// Writes `text` to the extension's log: the terminal the client was started
    /// from, and the extension's details in **Settings → Extensions**. It is
    /// cut at [`LOG_TEXT_MAX`] bytes. ([`Event::Log`] is VRChat's log.) From
    /// boundary 10.
    Log { text: String },
    /// Fires a signal of the namespace. Triggers and `on @NAME.signal` blocks
    /// run each time, even if `value` is the same as before.
    Signal { name: String, value: Value },
    /// Sends an HTTP request. [`Event::Http`] brings the whole response, or an
    /// error after 30 seconds. For a long or large response, use
    /// [`Endpoint::Http`].
    ///
    /// Redirects aren't followed: you get the 3xx response. A `Host` header is
    /// refused.
    Http {
        id: u64,
        method: String,
        url: String,
        headers: Vec<(String, Header)>,
        body: Option<Data>,
        /// The only certificate to accept
        /// ([`NetGrant::self_signed`](crate::NetGrant::self_signed)).
        #[serde(default)]
        certificate: Option<String>,
    },
    /// Opens connection `id`. The answer is [`Event::Opened`], or
    /// [`Event::Closed`] with the error.
    Open { id: u64, to: Endpoint },
    /// Sends `data` on connection `id`.
    Send { id: u64, data: Data },
    /// Stops reading connection `id`, or reads it again. While it is paused the
    /// sender has to wait, though up to 2 MiB that was already on its way still
    /// arrives. From boundary 10.
    Pause { id: u64, on: bool },
    /// Closes connection `id`, or stops listener `id`.
    Close { id: u64 },
    /// Listens on `port`. The answer is [`Event::Opened`] or [`Event::Closed`].
    /// After that, [`Event::Accepted`] brings each TCP connection and
    /// [`Event::Datagram`] each UDP datagram. `serve` is for TCP only.
    Listen {
        id: u64,
        proto: Proto,
        port: u16,
        #[serde(default)]
        serve: Serve,
    },
    /// Reads, writes or watches a value of the Bluetooth device open as `id`.
    /// The answer is an [`Event::Bluetooth`]. From boundary 10.
    Bluetooth { id: u64, request: crate::BtRequest },
    /// Shows the user a list of nearby devices to pick from: one, or several
    /// with `many`. The answer is [`Event::DevicesPicked`]. New picks are added
    /// to the earlier ones, and [`Event::Devices`] brings the full list.
    ///
    /// Only one picker can be open. A second request gets an empty answer. From
    /// boundary 10.
    PickDevices {
        id: u64,
        kind: crate::DeviceKind,
        many: bool,
    },
    /// Looks for a network device for up to 5 seconds. The answer is
    /// [`Event::DeviceLocated`]. Do this once per run before connecting to the
    /// device. While it runs, it counts toward
    /// [`NET_OPEN_MAX`](crate::NET_OPEN_MAX). From boundary 10.
    LocateDevice { device: String },
    /// Removes a device from those picked. [`Event::Devices`] brings the new
    /// list. Open connections to it stay open. From boundary 10.
    ForgetDevice { device: String },
    /// Sends a datagram from UDP listener `id` to `to` (`address:port`), which
    /// must have sent one to it.
    SendTo { id: u64, to: String, data: Data },
    /// Returns `value` to the script that made call `id` ([`Event::Call`]).
    /// Every call needs one reply, now or later, unless it was cancelled.
    Reply { id: u64, value: Value },
    /// Shows `view` on a page. A page is empty until it gets one.
    Page { page: String, view: Node },
    /// Sends [`Event::Timer`] after `after_ms`. A timer with the same id is
    /// replaced. Timers run on the client's tick, [`TICK_HZ`] times a second,
    /// so 0 means the next tick.
    Timer { id: String, after_ms: u32 },
    /// Cancels a timer.
    CancelTimer { id: String },
    /// Stores `value` under `key`. It is kept when the client restarts. A key
    /// is an identifier, and a value at most [`STORE_VALUE_MAX`] bytes.
    Store { key: String, value: String },
    /// Reads the store. The answer is [`Event::Loaded`].
    Load { key: String },
    /// Removes what is stored under `key`.
    Unstore { key: String },
    /// Stores a secret of at most [`SECRET_MAX`] bytes in the system keyring.
    /// The slot must be in [`Manifest::secrets`].
    StoreSecret { slot: String, value: String },
    /// Reads a secret. The answer is [`Event::SecretLoaded`].
    LoadSecret { slot: String },
    /// Removes a secret.
    UnstoreSecret { slot: String },
    /// Sets the items of a list that actions pick from ([`Param::options`]).
    /// Items that aren't valid ([`Item::fits`]) are dropped.
    Options { list: String, items: Vec<Item> },
    /// Answers [`Event::Resolve`] with the item's data, or none if the item is
    /// gone. The data must fit the parameters that use the list
    /// ([`Namespace::check_item`]).
    Resolved { id: u64, data: Value },
    /// Answers [`Event::Import`] with the item the data was saved as, or `None`
    /// if you refused it.
    Imported { id: u64, item: Option<Item> },
    /// Opens a window, or changes the view of one that is open.
    Window {
        id: String,
        title: String,
        view: Node,
    },
    /// Closes a window.
    CloseWindow { id: String },
    /// Opens a large modal over the main window, or changes the view of one
    /// that is open. Up to [`MODALS_MAX`] can be open.
    Modal {
        id: String,
        title: String,
        view: Node,
    },
    /// Closes a modal.
    CloseModal { id: String },
    /// Moves one part of a view without sending the view again, for something
    /// that changes many times a second. `view` is the id of a page, window or
    /// modal, and `id` the id of the plot or scene in it. Nothing happens if
    /// they don't exist.
    Mark {
        view: String,
        id: String,
        mark: Mark,
    },
    /// Calls `method` on a contact's copy of this extension. The answer is
    /// [`Event::Fired`]. The manifest needs [`Manifest::contacts`], and the
    /// method [`Method::contacts`].
    Fire {
        id: u64,
        contact: String,
        method: String,
        args: Vec<Value>,
    },
    /// Asks the user for a file. The answer is [`Event::Picked`] with its
    /// name and content, up to [`FILE_MAX`] bytes.
    PickFile {
        id: u64,
        #[serde(default)]
        filter: Option<FileFilter>,
    },
    /// Asks the user where to save `data`, up to [`FILE_MAX`] bytes,
    /// suggesting `name`. The answer is [`Event::Saved`].
    SaveFile { id: u64, name: String, data: Data },
    /// Shows a notification for up to [`NOTIFY_SECONDS_MAX`] seconds. The
    /// manifest needs [`Manifest::notifies`]. The body is at most
    /// [`NOTIFY_BODY_MAX`] bytes.
    ///
    /// A press on one of its buttons arrives as [`Event::Ui`] with an empty
    /// page and the button's id.
    Notify {
        title: String,
        body: String,
        seconds: u32,
        #[serde(default)]
        buttons: Vec<NotifyButton>,
    },
    /// Sets the line in the client's status bar, or removes it. The manifest
    /// needs [`Manifest::status`].
    Status(Option<Status>),
}

/// A button on a notification.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NotifyButton {
    /// The id that [`Event::Ui`] carries when it is pressed.
    pub id: String,
    pub label: String,
}

/// A filter in the file picker: a name to show and the file extensions it
/// allows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FileFilter {
    pub name: String,
    pub extensions: Vec<String>,
}

/// The largest file that can be picked or saved, in bytes.
pub const FILE_MAX: usize = 512 << 10;

/// The longest suggested file name, in bytes.
pub const FILE_NAME_MAX: usize = 128;

/// The most file extensions in one filter.
pub const FILE_EXTENSIONS_MAX: usize = 8;

/// The longest a notification can stay up, in seconds.
pub const NOTIFY_SECONDS_MAX: u32 = 300;

/// The most buttons on a notification.
pub const NOTIFY_BUTTONS_MAX: usize = 3;

/// The longest notification body, in bytes.
pub const NOTIFY_BODY_MAX: usize = 1024;

/// The largest stored value, in bytes.
pub const STORE_VALUE_MAX: usize = 1 << 20;

/// The most keys in an extension's store.
pub const STORE_KEYS_MAX: usize = 1024;

/// The largest store, all values together, in bytes.
pub const STORE_MAX: u64 = 64 << 20;

/// The longest text of one [`Command::Log`], in bytes.
pub const LOG_TEXT_MAX: usize = 4096;

/// The most [`Command::Load`]s waiting for an answer. More are dropped.
pub const LOADS_MAX: usize = 16;

/// The most timers running at the same time.
pub const TIMERS_MAX: usize = 64;

/// The most pages in a manifest.
pub const PAGES_MAX: usize = 8;

/// The most windows open at the same time.
pub const WINDOWS_MAX: usize = 1;

/// The most modals open at the same time.
pub const MODALS_MAX: usize = 5;

/// An item of a list that actions pick from. People see its label, and the
/// action stores its key. The extension keeps the item's data and gives it out
/// when asked ([`Event::Resolve`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Item {
    /// A store key ([`is_store_key`]), unique in the list.
    pub key: String,
    /// One line of up to [`OPTION_LABEL_MAX`] bytes, unique in the list.
    pub label: String,
}

impl Item {
    /// Whether the key ([`is_store_key`]) and the label ([`is_option_label`])
    /// are valid.
    pub fn fits(&self) -> bool {
        is_store_key(&self.key) && is_option_label(&self.label)
    }
}

/// Whether `label` is a valid item label: readable text of at most
/// [`OPTION_LABEL_MAX`] bytes.
pub fn is_option_label(label: &str) -> bool {
    is_text_label(label, OPTION_LABEL_MAX)
}

/// Returns `base` if it isn't taken, or else the first free one of `base (2)`,
/// `base (3)` and so on. Labels are cut to [`OPTION_LABEL_MAX`] bytes.
pub fn unique_label(base: &str, taken: impl Fn(&str) -> bool) -> String {
    (1..)
        .map(|n| match n {
            1 => cut_to(base, OPTION_LABEL_MAX).to_owned(),
            n => {
                let suffix = format!(" ({n})");
                format!("{}{suffix}", cut_to(base, OPTION_LABEL_MAX - suffix.len()))
            }
        })
        .find(|label| !taken(label))
        .expect("some label is free")
}

/// The most items in a list ([`Command::Options`]).
pub const OPTIONS_MAX: usize = 1024;

/// The largest secret, in bytes.
pub const SECRET_MAX: usize = 4096;

/// The most secret slots in a manifest.
pub const SECRETS_MAX: usize = 16;

/// The most calls waiting for a reply at the same time. More are answered with none.
pub const CALLS_MAX: usize = 256;

/// The most of those that can come from one contact.
pub const CONTACT_CALLS_MAX: usize = 64;

/// Whether `key` is a valid store key: an identifier of at most 64 bytes that
/// isn't a device name on Windows.
pub fn is_store_key(key: &str) -> bool {
    key.len() <= 64 && is_ident(key) && !is_device_name(key)
}
