//! Networking: permissions, endpoints and the data they carry.

use serde::{Deserialize, Serialize};

/// Permission to connect or listen somewhere.
///
/// ```
/// use vrc_we_sdk::*;
///
/// let grants = [
///     // An API on the internet.
///     NetGrant::domain("api.example.com", 443),
///     // A program on this computer.
///     NetGrant::loopback(12345),
///     // Hue bridges the user picks.
///     NetGrant::connect(NetTo::Device("_hue._tcp".into()), 443).self_signed(),
///     // Phones and other computers may connect here.
///     NetGrant::listen(NetTo::Lan("192.168.0.0/16".into()), 9100),
///     // Datagrams from this computer, on any of ten ports.
///     NetGrant::listen(NetTo::Loopback, 9200).udp().ports(9200, 9209),
/// ];
///
/// // The same as the first, in full.
/// let api = NetGrant {
///     what: NetWhat::Connect,
///     proto: Proto::Tcp,
///     to: NetTo::Domain {
///         name: "api.example.com".into(),
///         lan: false,
///     },
///     ports: Ports::one(443),
///     self_signed: false,
/// };
/// assert_eq!(api, grants[0]);
/// ```
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NetGrant {
    pub what: NetWhat,
    pub proto: Proto,
    pub to: NetTo,
    pub ports: Ports,
    /// Accepts certificates that no authority has signed, as many home devices
    /// use. Anyone between the user and the server could then pose as the
    /// server, and the install page warns about it.
    ///
    /// To prevent that, pass the SHA-256 of the certificate you expect as
    /// `certificate` when you connect. [`Event::Opened`](crate::Event::Opened)
    /// and [`HttpResponse`] tell you which one the server used. From boundary
    /// 10.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub self_signed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum NetWhat {
    Connect,
    Listen,
}

/// HTTP and WebSocket connections use TCP.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Proto {
    Tcp,
    Udp,
}

/// What a [`NetGrant`] reaches.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum NetTo {
    /// This computer.
    Loopback,
    /// The local network: an address range (`192.168.1.0/24`) or an mDNS name
    /// (`printer.local`, `*.local`). A range covers private addresses only.
    Lan(String),
    /// A name on the internet, or every name under one (`*.example.com`). Set
    /// `lan` if the name points to addresses on the local network.
    Domain { name: String, lan: bool },
    /// Anywhere. The client asks the user about each new host.
    Any,
    /// Devices on the local network that the user picks
    /// ([`Command::PickDevices`](crate::Command::PickDevices)). They are found
    /// by the DNS-SD service they announce, such as `_hue._tcp`. From boundary
    /// 10.
    Device(String),
}

/// A range of ports, both ends included.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ports {
    pub from: u16,
    pub to: u16,
}

impl Ports {
    pub fn one(port: u16) -> Self {
        Self {
            from: port,
            to: port,
        }
    }

    pub fn contains(&self, port: u16) -> bool {
        (self.from..=self.to).contains(&port)
    }
}

/// The most network grants in a manifest.
pub const NET_GRANTS_MAX: usize = 16;

impl NetGrant {
    /// TCP connections to `to` on `port`.
    pub fn connect(to: NetTo, port: u16) -> Self {
        Self {
            what: NetWhat::Connect,
            proto: Proto::Tcp,
            to,
            ports: Ports::one(port),
            self_signed: false,
        }
    }

    /// TCP connections to a name on the internet, or every name under one
    /// (`*.example.com`), on `port`.
    pub fn domain(name: impl Into<String>, port: u16) -> Self {
        let name = name.into();
        Self::connect(NetTo::Domain { name, lan: false }, port)
    }

    /// TCP connections to this computer on `port`.
    pub fn loopback(port: u16) -> Self {
        Self::connect(NetTo::Loopback, port)
    }

    /// TCP connections from `from` to a listener on `port`.
    pub fn listen(from: NetTo, port: u16) -> Self {
        Self {
            what: NetWhat::Listen,
            ..Self::connect(from, port)
        }
    }

    /// Makes it a grant for UDP.
    pub fn udp(mut self) -> Self {
        self.proto = Proto::Udp;
        self
    }

    /// Makes it cover the ports `from` to `to`, both included.
    pub fn ports(mut self, from: u16, to: u16) -> Self {
        self.ports = Ports { from, to };
        self
    }

    /// Makes it accept self-signed certificates.
    pub fn self_signed(mut self) -> Self {
        self.self_signed = true;
        self
    }

    /// Whether the install page warns about it. That is the case for a grant
    /// that reaches anywhere, a large address range (over a /16 in IPv4 or a
    /// /48 in IPv6) or every port, that listens beyond this computer, or that
    /// accepts any certificate from the internet.
    pub fn broad(&self) -> bool {
        let wide = match &self.to {
            NetTo::Any => true,
            NetTo::Lan(mask) => lan_mask(mask).is_some_and(|(ip, bits)| match ip {
                std::net::IpAddr::V4(_) => bits < 16,
                std::net::IpAddr::V6(_) => bits < 48,
            }),
            NetTo::Loopback | NetTo::Domain { .. } | NetTo::Device(_) => false,
        };
        let every_port = self.ports.from <= 1 && self.ports.to == u16::MAX;
        let listens_out = self.what == NetWhat::Listen && self.to != NetTo::Loopback;
        // Told apart from the real site by nothing, over the internet.
        let posed = self.self_signed && matches!(self.to, NetTo::Domain { .. });
        wide || every_port || listens_out || posed
    }

    /// Returns what is wrong with it.
    pub(crate) fn check(&self) -> Result<(), &'static str> {
        let connects = self.what == NetWhat::Connect;
        match &self.to {
            NetTo::Loopback | NetTo::Any => {}
            NetTo::Lan(lan) if lan_mask(lan).is_some() || is_mdns_name(lan) => {}
            NetTo::Lan(_) => {
                return Err("`Lan` takes an address range (192.168.1.0/24) or a .local name")
            }
            NetTo::Domain { .. } | NetTo::Device(_) if !connects => {
                return Err("`Domain` and `Device` can only be used to connect")
            }
            NetTo::Domain { name, .. } if is_domain(name.strip_prefix("*.").unwrap_or(name)) => {}
            NetTo::Domain { .. } => {
                return Err("`Domain` takes a name (example.com or *.example.com), without https://, a port or a path")
            }
            NetTo::Device(service) => match service_proto(service) {
                None => return Err("`Device` takes a service type such as _hue._tcp"),
                Some(proto) if proto != self.proto => {
                    return Err("its protocol and the end of its service type, _tcp or _udp, differ")
                }
                Some(_) => {}
            },
        }
        if self.ports.from == 0 || self.ports.from > self.ports.to {
            return Err("its ports must go from 1 or more up to the same or a higher one");
        }
        if self.self_signed && !(connects && self.proto == Proto::Tcp) {
            return Err("`self_signed` is for TCP connections only");
        }
        Ok(())
    }
}

/// Splits an address range (`192.168.1.0/24`) into its address and prefix
/// length.
pub fn lan_mask(mask: &str) -> Option<(std::net::IpAddr, u8)> {
    let (addr, bits) = mask.split_once('/')?;
    let addr: std::net::IpAddr = addr.parse().ok()?;
    let bits: u8 = bits.parse().ok()?;
    let max = if addr.is_ipv4() { 32 } else { 128 };
    (bits <= max).then_some((addr, bits))
}

/// Whether `name` is an mDNS name (`name.local`) or `*.local`.
pub fn is_mdns_name(name: &str) -> bool {
    name.strip_suffix(".local")
        .is_some_and(|rest| rest == "*" || (is_domain(rest) && !rest.contains('*')))
}

/// The protocol of a DNS-SD service type (`_hue._tcp`, `_osc._udp`), or `None`
/// if it isn't one.
pub fn service_proto(service: &str) -> Option<Proto> {
    let (name, proto) = service.strip_prefix('_')?.split_once('.')?;
    let named = (1..=15).contains(&name.len())
        && !name.starts_with('-')
        && !name.ends_with('-')
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    match proto {
        "_tcp" if named => Some(Proto::Tcp),
        "_udp" if named => Some(Proto::Udp),
        _ => None,
    }
}

/// Whether `name` is a DNS name with at least one dot, or `localhost`.
/// Addresses and `.local` names aren't.
fn is_domain(name: &str) -> bool {
    name.len() <= 253
        && name.parse::<std::net::IpAddr>().is_err()
        && !name.ends_with(".local")
        && name.split('.').all(|l| {
            !l.is_empty()
                && l.len() <= 63
                && !l.starts_with('-')
                && !l.ends_with('-')
                && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
        && (name.contains('.') || name == "localhost")
}

/// What to connect to.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Endpoint {
    /// A WebSocket (`ws://` or `wss://`). [`Endpoint::ws`] makes a plain one.
    ///
    /// `protocols` are the subprotocols you accept, best first. The connection
    /// fails if the server picks none of them.
    Ws {
        url: String,
        #[serde(default)]
        protocols: Vec<String>,
        #[serde(default)]
        headers: Vec<(String, Header)>,
        /// See [`NetGrant::self_signed`].
        #[serde(default)]
        certificate: Option<String>,
    },
    /// A TCP connection, with TLS if `tls` is set. Data arrives in chunks of up
    /// to [`NET_CHUNK_MAX`] bytes. [`Endpoint::tcp`] makes one without TLS.
    Tcp {
        host: String,
        port: u16,
        #[serde(default)]
        tls: bool,
        /// See [`NetGrant::self_signed`].
        #[serde(default)]
        certificate: Option<String>,
    },
    /// UDP datagrams to and from one address.
    Udp { host: String, port: u16 },
    /// An HTTP request whose response arrives in chunks. It can be as long or
    /// as large as needed, such as a download or server-sent events. Redirects
    /// aren't followed. From boundary 10.
    Http {
        method: String,
        url: String,
        headers: Vec<(String, Header)>,
        body: Option<Data>,
        /// See [`NetGrant::self_signed`].
        #[serde(default)]
        certificate: Option<String>,
    },
    /// A Bluetooth device, by its id ([`Device::id`](crate::Device::id)). The
    /// client looks for it for up to 15 seconds. Only one connection to a
    /// device can be open, across all extensions. From boundary 10.
    Bluetooth { device: String },
}

impl Endpoint {
    /// A WebSocket without subprotocols or headers.
    pub fn ws(url: impl Into<String>) -> Self {
        Self::Ws {
            url: url.into(),
            protocols: Vec::new(),
            headers: Vec::new(),
            certificate: None,
        }
    }

    /// A TCP connection without TLS.
    pub fn tcp(host: impl Into<String>, port: u16) -> Self {
        Self::Tcp {
            host: host.into(),
            port,
            tls: false,
            certificate: None,
        }
    }
}

/// A server's response when a WebSocket or an HTTP connection opened.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Answer {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    /// The WebSocket subprotocol agreed on.
    pub protocol: Option<String>,
}

/// What a TCP listener speaks.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub enum Serve {
    /// Plain bytes.
    #[default]
    Raw,
    /// WebSocket. `protocols` are the subprotocols you accept, best first. A
    /// client that offers others only is refused.
    ///
    /// `origins` are the web pages that may connect, such as
    /// `https://example.com`, or `null` for a local file. Any page open in the
    /// user's browser could try, so browsers are refused unless their page is
    /// listed. Other programs can always connect.
    Ws {
        protocols: Vec<String>,
        origins: Vec<String>,
    },
}

/// The most subprotocols, origins or headers in one command.
pub const NET_NAMES_MAX: usize = 32;

/// The code and reason a WebSocket was closed with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WsClose {
    pub code: u16,
    pub reason: String,
}

/// The largest chunk of a TCP stream, and the largest UDP datagram, in bytes.
pub const NET_CHUNK_MAX: usize = 64 * 1024;

/// Set in the ids of accepted connections
/// ([`Event::Accepted`](crate::Event::Accepted)). Don't set it in your own ids.
pub const ACCEPTED_ID: u64 = 1 << 63;

/// Text or bytes. It converts from `&str`, `String`, `Vec<u8>` and byte arrays.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Data {
    Text(String),
    Bytes(#[serde(with = "base64_bytes")] Vec<u8>),
}

impl Data {
    pub fn len(&self) -> usize {
        match self {
            Data::Text(t) => t.len(),
            Data::Bytes(b) => b.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The data as text. Bytes that aren't UTF-8 are replaced with `U+FFFD`.
    pub fn into_text(self) -> String {
        match self {
            Data::Text(text) => text,
            Data::Bytes(bytes) => match String::from_utf8(bytes) {
                Ok(text) => text,
                Err(e) => String::from_utf8_lossy(e.as_bytes()).into_owned(),
            },
        }
    }

    /// The data as bytes.
    pub fn as_bytes(&self) -> &[u8] {
        match self {
            Data::Text(text) => text.as_bytes(),
            Data::Bytes(bytes) => bytes,
        }
    }
}

impl From<&str> for Data {
    fn from(text: &str) -> Self {
        Self::Text(text.to_owned())
    }
}

impl From<String> for Data {
    fn from(text: String) -> Self {
        Self::Text(text)
    }
}

impl From<Vec<u8>> for Data {
    fn from(bytes: Vec<u8>) -> Self {
        Self::Bytes(bytes)
    }
}

impl From<&[u8]> for Data {
    fn from(bytes: &[u8]) -> Self {
        Self::Bytes(bytes.to_owned())
    }
}

impl<const N: usize> From<[u8; N]> for Data {
    fn from(bytes: [u8; N]) -> Self {
        Self::Bytes(bytes.to_vec())
    }
}

mod base64_bytes {
    use base64::Engine;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(bytes: &[u8], s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&base64::engine::general_purpose::STANDARD.encode(bytes))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<u8>, D::Error> {
        let text = String::deserialize(d)?;
        base64::engine::general_purpose::STANDARD
            .decode(text)
            .map_err(serde::de::Error::custom)
    }
}

/// The value of a request header.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Header {
    Text(String),
    /// A slot in the keyring. The client fills it in, so the extension doesn't
    /// need to read the secret.
    Secret(String),
}

impl From<&str> for Header {
    fn from(text: &str) -> Self {
        Self::Text(text.to_owned())
    }
}

impl From<String> for Header {
    fn from(text: String) -> Self {
        Self::Text(text)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HttpResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Data,
    /// The SHA-256 of the server's certificate, in hex.
    #[serde(default)]
    pub certificate: Option<String>,
}

/// The largest HTTP body and the largest message on a connection, in bytes.
/// What arrives through [`Endpoint::Http`] has no limit.
pub const NET_BODY_MAX: usize = 1024 * 1024;

/// The most HTTP requests, connections and listeners open at the same time, those from
/// [`Cx::http`](crate::tasks::Cx::http), [`Cx::open`](crate::tasks::Cx::open) and
/// the like. With tasks, more wait for their turn. The client refuses a
/// [`Command`](crate::Command) sent past it.
pub const NET_OPEN_MAX: usize = 64;

/// The most connections accepted by listeners open at the same time. More are closed as
/// they arrive.
pub const NET_ACCEPTED_MAX: usize = 64;
