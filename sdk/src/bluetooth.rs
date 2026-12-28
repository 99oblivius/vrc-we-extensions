//! Bluetooth Low Energy.

use serde::{Deserialize, Serialize};

use crate::Data;

/// The most Bluetooth grants in a manifest.
pub const BT_GRANTS_MAX: usize = 4;

/// The most services in a grant.
pub const BT_SERVICES_MAX: usize = 16;

/// The longest name to find devices by, in bytes.
pub const BT_NAME_MAX: usize = 29;

/// The largest value of a characteristic, in bytes.
pub const BT_VALUE_MAX: usize = 512;

/// Permission to use Bluetooth Low Energy devices that the user picks.
///
/// `find` decides which devices they can pick from. `services` are the services
/// you use, besides the one in `find`. A service is a UUID, in full or as four
/// hex digits (`180d`).
///
/// Services of keyboards, security keys and firmware updates are refused, as in
/// browsers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BtGrant {
    pub find: BtFind,
    pub services: Vec<String>,
}

impl BtGrant {
    /// Devices that advertise `service`.
    pub fn service(service: impl Into<String>) -> Self {
        Self {
            find: BtFind::Service(service.into()),
            services: Vec::new(),
        }
    }

    /// Devices whose name starts with `name`, and the services used on them.
    pub fn name<S: Into<String>>(
        name: impl Into<String>,
        services: impl IntoIterator<Item = S>,
    ) -> Self {
        Self {
            find: BtFind::Name(name.into()),
            services: services.into_iter().map(Into::into).collect(),
        }
    }
}

/// How to find devices.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BtFind {
    /// By a service they advertise.
    Service(String),
    /// By how their name starts, for devices that don't advertise a service.
    Name(String),
}

/// A characteristic, by the UUIDs of its service and its own.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct BtId {
    pub service: String,
    pub characteristic: String,
}

impl BtId {
    pub fn new(service: impl Into<String>, characteristic: impl Into<String>) -> Self {
        Self {
            service: service.into(),
            characteristic: characteristic.into(),
        }
    }
}

/// A characteristic a device has, and what can be done with it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BtCharacteristic {
    /// With full-length UUIDs.
    pub at: BtId,
    pub read: bool,
    pub write: bool,
    /// It accepts writes without confirmation.
    pub write_silent: bool,
    pub notify: bool,
}

/// A request to a Bluetooth device
/// ([`Command::Bluetooth`](crate::Command::Bluetooth)).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum BtRequest {
    /// The answer is [`BtEvent::Read`].
    Read(BtId),
    /// Writes up to [`BT_VALUE_MAX`] bytes. The answer is [`BtEvent::Written`].
    /// A `silent` write is faster, but the device doesn't confirm it.
    Write { at: BtId, value: Data, silent: bool },
    /// Subscribes to changes ([`BtEvent::Changed`]), or unsubscribes.
    Watch { at: BtId, on: bool },
}

/// News from a Bluetooth device
/// ([`Event::Bluetooth`](crate::Event::Bluetooth)).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum BtEvent {
    /// The characteristics it has in the services you may use. Sent once, after
    /// it opens.
    Offers(Vec<BtCharacteristic>),
    /// The answer to [`BtRequest::Read`].
    Read {
        at: BtId,
        value: Result<Data, String>,
    },
    /// The answer to [`BtRequest::Write`].
    Written { at: BtId, error: Option<String> },
    /// Subscribing failed.
    Unwatched { at: BtId, error: String },
    /// A value you subscribed to changed.
    Changed { at: BtId, value: Data },
}

/// What a four-digit UUID is short for, after its digits.
const BASE: &str = "-0000-1000-8000-00805f9b34fb";

/// The full, lowercase form of a UUID, or `None` if it isn't one.
pub fn bt_uuid(uuid: &str) -> Option<String> {
    let uuid = uuid.to_ascii_lowercase();
    let hex = |s: &str| s.bytes().all(|b| b.is_ascii_hexdigit());
    if uuid.len() == 4 && hex(&uuid) {
        return Some(format!("0000{uuid}{BASE}"));
    }
    let parts: Vec<&str> = uuid.split('-').collect();
    let whole = parts.iter().map(|p| p.len()).eq([8, 4, 4, 4, 12]) && parts.iter().all(|p| hex(p));
    whole.then_some(uuid)
}

/// Services no extension may use, from Web Bluetooth's blocklist: keyboards and
/// mice, security keys, and firmware updates without signatures.
const BLOCKED: [&str; 7] = [
    "00001812-0000-1000-8000-00805f9b34fb",
    "0000fffd-0000-1000-8000-00805f9b34fb",
    "0000fff9-0000-1000-8000-00805f9b34fb",
    "0000fde2-0000-1000-8000-00805f9b34fb",
    "00001530-1212-efde-1523-785feabcd123",
    "f000ffc0-0451-4000-b000-000000000000",
    "00060000-0000-1000-8000-00805f9b34fb",
];

impl BtGrant {
    /// Whether it allows service `uuid`.
    pub fn names(&self, uuid: &str) -> bool {
        let uuid = bt_uuid(uuid);
        uuid.is_some() && self.all().any(|s| bt_uuid(s) == uuid)
    }

    /// Every service it allows.
    pub fn all(&self) -> impl Iterator<Item = &str> {
        let found = match &self.find {
            BtFind::Service(service) => Some(service.as_str()),
            BtFind::Name(_) => None,
        };
        found
            .into_iter()
            .chain(self.services.iter().map(String::as_str))
    }

    pub(crate) fn sound(&self) -> bool {
        let usable = |s: &str| bt_uuid(s).is_some_and(|s| !BLOCKED.contains(&s.as_str()));
        let named = match &self.find {
            BtFind::Service(_) => true,
            BtFind::Name(name) => crate::validate::is_text_label(name, BT_NAME_MAX),
        };
        named
            && self.services.len() <= BT_SERVICES_MAX
            && self.all().count() > 0
            && self.all().all(usable)
    }
}
