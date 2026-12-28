//! The manifest: what an extension is, what it offers and what it may use.

use crate::*;

use serde::{Deserialize, Serialize};

/// What an extension is, what it offers and what it may use. The user sees it
/// before installing, and the client enforces it.
///
/// Leave out what you don't use with `..Manifest::default()`, or with
/// [`..from_cargo!()`](crate::from_cargo), which also fills in what
/// `Cargo.toml` says. The parts can be written in full, or with their
/// constructors:
///
/// ```
/// use vrc_we_sdk::*;
///
/// let manifest = Manifest {
///     author: "you".into(),
///     namespace: Some(
///         Namespace::new("LAMP")
///             .field(Field::new("on", Shape::Bool).writable().summary("Whether it is lit"))
///             .method(Method::new("dim").param(Param::new("to", Shape::between(0.0, 1.0))))
///             .signal(Signal::new("burnt", "Lamp burnt out")),
///     ),
///     pages: vec![Page::new("main", "Lamp")],
///     actions: vec![Action::call("Dim the lamp", "dim"), Action::set("Set the lamp")],
///     conditions: vec![Condition::new("Lamp is on", "on")],
///     network: vec![NetGrant::domain("api.example.com", 443)],
///     osc_write: vec!["/input/".into(), "/avatar/parameters/Lamp".into()],
///     ..from_cargo!()
/// };
/// assert_eq!(manifest.validate(), Ok(()));
/// ```
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Manifest {
    /// Letters, digits and `_`, not starting with a digit. Must be unique in
    /// the repository that lists it.
    pub name: String,
    /// One line of up to 64 bytes.
    pub author: String,
    pub version: String,
    /// What scripts and mappings can use.
    pub namespace: Option<Namespace>,
    /// The OSC addresses it receives ([`Event::Osc`]). One that ends in `/`
    /// covers every address under it (`/usercamera/`), and `/` covers all of
    /// them. Any other is a single address (`/avatar/parameters/Mood`).
    ///
    /// An avatar can have hundreds of parameters that change many times a
    /// second, so only name the ones you use, and avoid all of
    /// `/avatar/parameters/`.
    pub osc_read: Vec<String>,
    /// The OSC addresses it may send to ([`Command::Osc`]), in the same form.
    pub osc_write: Vec<String>,
    /// Its pages in the client's pages panel.
    pub pages: Vec<Page>,
    /// The actions a mapping can use.
    pub actions: Vec<Action>,
    /// The conditions a mapping can trigger on.
    #[serde(default)]
    pub conditions: Vec<Condition>,
    /// The names of its slots in the system keyring ([`Command::StoreSecret`]).
    #[serde(default)]
    pub secrets: Vec<String>,
    /// It may show notifications ([`Command::Notify`]).
    #[serde(default)]
    pub notifies: bool,
    /// Where it may connect and listen.
    #[serde(default)]
    pub network: Vec<NetGrant>,
    /// The Bluetooth devices the user can pick for it.
    #[serde(default)]
    pub bluetooth: Vec<crate::BtGrant>,
    /// The lines of VRChat's log it receives ([`Event::Log`]), by how they
    /// start after the time and level. The log contains player names.
    #[serde(default)]
    pub log_prefixes: Vec<String>,
    /// The icons its views can show ([`Glyph`]).
    #[serde(default)]
    pub icons: Vec<Icon>,
    /// Terms to accept before installing.
    #[serde(default)]
    pub terms: Option<Terms>,
    /// It sees which contacts the user is controlling ([`Event::Contacts`])
    /// and may call methods on their copy of the extension ([`Command::Fire`]).
    #[serde(default)]
    pub contacts: bool,
    /// It may show a line in the client's status bar ([`Command::Status`]).
    #[serde(default)]
    pub status: bool,
    /// It sees the world, instance and avatar ([`Event::Game`]).
    #[serde(default)]
    pub game: bool,
    /// It sees the names of players ([`Game::players`]). Needs `game`.
    #[serde(default)]
    pub players: bool,
    /// What it does, in at most [`DESCRIPTION_MAX`] bytes.
    #[serde(default)]
    pub description: String,
    /// An `https` link to its documentation.
    #[serde(default)]
    pub documentation: String,
    /// Its license.
    #[serde(default)]
    pub license: String,
    /// Its page in the client's script docs, in Markdown, at most [`DOCS_MAX`]
    /// bytes. Use `include_str!("docs.md")`.
    ///
    /// The client adds a title and a list of the fields, methods and signals,
    /// so use the page for explanations and examples. Each `## ` heading
    /// becomes an entry in its table of contents. It needs a namespace.
    #[serde(default)]
    pub docs: String,
}

/// A [`Manifest`] with the name, author, version, description, documentation
/// link (`homepage`) and license from the crate's `Cargo.toml`. A `-` in the
/// name becomes `_`.
///
/// ```
/// use vrc_we_sdk::*;
///
/// let manifest = Manifest {
///     pages: vec![Page::new("main", "My page")],
///     ..from_cargo!()
/// };
/// assert_eq!(manifest.name, "vrc_we_sdk");
/// ```
#[macro_export]
macro_rules! from_cargo {
    () => {
        $crate::Manifest {
            name: ::core::env!("CARGO_PKG_NAME").replace('-', "_"),
            author: $crate::cargo_authors(::core::env!("CARGO_PKG_AUTHORS")),
            version: ::core::env!("CARGO_PKG_VERSION").to_owned(),
            description: ::core::env!("CARGO_PKG_DESCRIPTION").to_owned(),
            documentation: ::core::env!("CARGO_PKG_HOMEPAGE").to_owned(),
            license: ::core::env!("CARGO_PKG_LICENSE").to_owned(),
            ..$crate::Manifest::default()
        }
    };
}

/// Formats `env!("CARGO_PKG_AUTHORS")` for [`Manifest::author`]. The client
/// refuses a module whose author differs from its entry in the repository's
/// index, and the index uses this format.
pub fn cargo_authors(authors: &str) -> String {
    authors.replace(':', ", ")
}

/// The longest description, in bytes.
pub const DESCRIPTION_MAX: usize = 1024;
/// The longest documentation link, in bytes.
pub const DOCUMENTATION_MAX: usize = 2048;
/// The longest docs page, in bytes.
pub const DOCS_MAX: usize = 32 << 10;
/// The longest summary of a field or a method, in characters.
pub const SUMMARY_MAX: usize = 50;

/// Terms the user accepts before installing: your own, or those of a service
/// you use. Give the text (`inline`) or a link (`url`).
///
/// The client asks again when `sha256` changes, or without one, when the text
/// or the link does. It never downloads the link.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Terms {
    /// The name of the terms.
    pub label: String,
    /// An `https` link to them.
    #[serde(default)]
    pub url: String,
    /// The text, at most [`TERMS_INLINE_MAX`] bytes.
    #[serde(default)]
    pub inline: String,
    /// The SHA-256 of the text, in lowercase hex. Change it to have the terms
    /// at `url` accepted again.
    #[serde(default)]
    pub sha256: String,
}

/// The longest inline terms, in bytes.
pub const TERMS_INLINE_MAX: usize = 16 << 10;

/// An SVG icon, and the name its views use for it. The SVG must be
/// self-contained ([`icon_is_self_contained`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Icon {
    pub name: String,
    pub svg: String,
}

/// The most icons in a manifest.
pub const ICONS_MAX: usize = 64;

/// The largest icon, in bytes.
pub const ICON_MAX: usize = 8 << 10;

/// Whether `svg` loads nothing from outside itself. It may not contain images,
/// scripts, entities or imports, and links must point inside the file (`#…`).
pub fn icon_is_self_contained(svg: &str) -> bool {
    let s = svg.to_ascii_lowercase();
    let banned = [
        "<image",
        "feimage",
        "<!entity",
        "<!doctype",
        "@import",
        "<script",
        "<foreignobject",
    ];
    // What follows `at`, past spaces, `=`, `(` and quotes.
    let local = |at: usize| {
        s[at..]
            .trim_start_matches(|c: char| c.is_ascii_whitespace() || "=(\"'".contains(c))
            .starts_with('#')
    };
    !banned.iter().any(|b| s.contains(b))
        && s.match_indices("href").all(|(i, _)| local(i + 4))
        && s.match_indices("url(").all(|(i, _)| local(i + 4))
}

/// A contact. The id is different for every extension. The label is the
/// user's own name for them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Contact {
    pub id: String,
    pub label: String,
}

/// An action a mapping can use.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Action {
    /// Its name in the action editor (`Play track`). Mappings store it, so
    /// changing it breaks the ones that use it.
    pub label: String,
    pub does: Does,
    /// Whether macros can use it as a step.
    #[serde(default = "offered")]
    pub in_macros: bool,
}

fn offered() -> bool {
    true
}

/// A condition a mapping can trigger on: the value of a field.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Condition {
    /// Its name in the trigger editor (`Camera mode`). Mappings store it, so
    /// changing it breaks the ones that use it.
    pub label: String,
    /// The field to compare, a [`Shape::Bool`] or [`Shape::Number`].
    pub field: String,
}

/// What an [`Action`] does.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Does {
    /// Calls this method. The user fills in its parameters.
    Call(String),
    /// Sets a writable field that the user chooses.
    Set,
}

/// A page in the client's pages panel. [`Command::Page`] sets what it shows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Page {
    pub id: String,
    pub title: String,
}

/// What scripts can use: `@NAME.field`, `@NAME.method()` and `on @NAME.signal`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Namespace {
    /// In capitals: `CAMERA` for `@CAMERA`.
    pub name: String,
    pub fields: Vec<Field>,
    pub methods: Vec<Method>,
    #[serde(default)]
    pub signals: Vec<Signal>,
}

/// Something that happens, such as a chat message. Mappings and scripts can
/// react to it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Signal {
    /// Fields, methods and signals can't share a name.
    pub name: String,
    /// Its name in the trigger editor (`Track ended`).
    pub label: String,
    /// The value it carries, or [`Shape::None`].
    pub payload: Shape,
}

/// A value scripts can read.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Field {
    pub name: String,
    /// What it can hold.
    pub shape: Shape,
    /// Scripts and pages can set it ([`Event::Write`]).
    pub writable: bool,
    /// Contacts with control can read it, and set it if it is writable.
    #[serde(default)]
    pub shared: bool,
    /// What it holds, in at most [`SUMMARY_MAX`] characters. Shown in the
    /// script editor and the docs.
    #[serde(default)]
    pub summary: String,
}

/// A function scripts can call.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Method {
    pub name: String,
    pub params: Vec<Param>,
    /// What it returns. A reply of another shape becomes none.
    pub returns: Shape,
    /// It may take as long as it needs. The script waits for the reply, and
    /// [`Event::Cancel`] arrives if it stops waiting. Without this, a reply
    /// that takes more than two seconds becomes none.
    pub coroutine: bool,
    /// The writable fields it changes. When control ends, the client restores
    /// them, as it does for fields a script sets.
    pub moves: Vec<String>,
    /// Contacts with control can call it, from their scripts
    /// (`@NAME.|contact|.method()`) or from their copy of the extension
    /// ([`Command::Fire`]).
    #[serde(default)]
    pub contacts: bool,
    /// What it does, in at most [`SUMMARY_MAX`] characters. Shown in the script
    /// editor and the docs.
    #[serde(default)]
    pub summary: String,
}

/// A parameter of a method.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Param {
    pub name: String,
    pub shape: Shape,
    /// In an action, the user picks this from the list with this name
    /// ([`Command::Options`]). The action stores the item's key. When it runs,
    /// the client asks for the item's data ([`Event::Resolve`]) and passes
    /// that.
    pub options: Option<String>,
    /// It can be left out, and is then [`Value::None`]. Optional parameters
    /// come last.
    #[serde(default)]
    pub optional: bool,
}

/// The most fields in a namespace.
pub const FIELDS_MAX: usize = 256;

/// The most methods in a namespace.
pub const METHODS_MAX: usize = 256;

/// The most signals in a namespace.
pub const SIGNALS_MAX: usize = 64;

/// The most parameters of a method.
pub const PARAMS_MAX: usize = 16;

impl Manifest {
    /// Whether it receives a log line with this message.
    pub fn reads_log(&self, message: &str) -> bool {
        self.log_prefixes
            .iter()
            .any(|p| message.starts_with(p.as_str()))
    }
}

impl Namespace {
    /// `name` is in capitals: `CAMERA` for `@CAMERA`.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            ..Self::default()
        }
    }

    pub fn field(mut self, field: Field) -> Self {
        self.fields.push(field);
        self
    }

    pub fn method(mut self, method: Method) -> Self {
        self.methods.push(method);
        self
    }

    pub fn signal(mut self, signal: Signal) -> Self {
        self.signals.push(signal);
        self
    }
}

impl Field {
    /// A field that scripts can read and only the extension can set.
    pub fn new(name: impl Into<String>, shape: Shape) -> Self {
        Self {
            name: name.into(),
            shape,
            ..Self::default()
        }
    }

    pub fn writable(mut self) -> Self {
        self.writable = true;
        self
    }

    pub fn shared(mut self) -> Self {
        self.shared = true;
        self
    }

    pub fn summary(mut self, summary: impl Into<String>) -> Self {
        self.summary = summary.into();
        self
    }
}

impl Method {
    /// A method without parameters that returns nothing.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            ..Self::default()
        }
    }

    pub fn param(mut self, param: Param) -> Self {
        self.params.push(param);
        self
    }

    pub fn returns(mut self, shape: Shape) -> Self {
        self.returns = shape;
        self
    }

    pub fn coroutine(mut self) -> Self {
        self.coroutine = true;
        self
    }

    /// Adds a field to [`moves`](Self::moves).
    pub fn moves(mut self, field: impl Into<String>) -> Self {
        self.moves.push(field.into());
        self
    }

    pub fn contacts(mut self) -> Self {
        self.contacts = true;
        self
    }

    pub fn summary(mut self, summary: impl Into<String>) -> Self {
        self.summary = summary.into();
        self
    }
}

impl Param {
    pub fn new(name: impl Into<String>, shape: Shape) -> Self {
        Self {
            name: name.into(),
            shape,
            ..Self::default()
        }
    }

    pub fn optional(mut self) -> Self {
        self.optional = true;
        self
    }

    /// Has the user pick it from `list` in an action.
    pub fn options(mut self, list: impl Into<String>) -> Self {
        self.options = Some(list.into());
        self
    }
}

impl Signal {
    /// A signal that carries nothing. `label` is its name in the trigger
    /// editor.
    pub fn new(name: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            label: label.into(),
            payload: Shape::None,
        }
    }

    pub fn payload(mut self, shape: Shape) -> Self {
        self.payload = shape;
        self
    }
}

impl Page {
    pub fn new(id: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
        }
    }
}

impl Action {
    /// Calls `method`. Macros can use it too.
    pub fn call(label: impl Into<String>, method: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            does: Does::Call(method.into()),
            in_macros: true,
        }
    }

    /// Sets a writable field that the user chooses. Macros can use it too.
    pub fn set(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            does: Does::Set,
            in_macros: true,
        }
    }
}

impl Condition {
    /// Compares `field`.
    pub fn new(label: impl Into<String>, field: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            field: field.into(),
        }
    }
}

impl Icon {
    pub fn new(name: impl Into<String>, svg: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            svg: svg.into(),
        }
    }
}
