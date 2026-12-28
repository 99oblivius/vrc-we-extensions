//! Devices the user picks, on the network or over Bluetooth.

use serde::{Deserialize, Serialize};

use crate::BtFind;

/// Which devices to pick from. The manifest needs a grant for it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DeviceKind {
    /// Devices on the local network, by the service in a
    /// [`NetTo::Device`](crate::NetTo::Device) grant.
    Network(String),
    /// Bluetooth devices, by the `find` of a [`BtGrant`](crate::BtGrant).
    Bluetooth(BtFind),
}

/// A device the user picked. It may be switched off or out of reach. It is
/// remembered until the user removes it in Settings or the extension does
/// ([`Command::ForgetDevice`](crate::Command::ForgetDevice)).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Device {
    /// Stays the same between runs. Every extension gets a different one.
    pub id: String,
    pub kind: DeviceKind,
    /// The name it had when it was picked. Two devices can have the same one.
    pub name: String,
}

/// Where a device is on the network.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceAt {
    /// Its address, to use in URLs and [`Endpoint`](crate::Endpoint)s.
    pub host: String,
    /// The port it announces. You can only connect to the ports in the grant.
    pub port: u16,
    /// The `key=value` pairs it announces (its TXT record).
    pub txt: Vec<String>,
}
