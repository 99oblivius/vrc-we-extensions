//! The checks the client makes on manifests, calls and values.

use std::collections::HashSet;

use crate::*;

/// Why the client refuses a manifest.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
#[non_exhaustive]
pub enum ManifestError {
    #[error("the {what} \"{name}\" isn't valid: it must be {rule}")]
    BadName {
        /// What it names.
        what: &'static str,
        name: String,
        rule: &'static str,
    },
    #[error("\"{0}\" is declared twice")]
    Duplicate(String),
    #[error("\"{0}\" has no type")]
    Untyped(String),
    #[error("\"{0}\" has an empty range or tuple, or exceeds the client's limits")]
    BadShape(String),
    #[error("its {0} is too long or unreadable, or its address isn't https")]
    BadDetail(&'static str),
    #[error("it sets `players` without `game`, which it needs")]
    PlayersWithoutGame,
    #[error("the summary of \"{0}\" is longer than {SUMMARY_MAX} characters or unreadable")]
    BadSummary(String),
    #[error("{method} declares a required parameter \"{param}\" after an optional one")]
    RequiredAfterOptional { method: String, param: String },
    #[error("{method} moves \"{field}\", which isn't a writable field")]
    MovesUnknown { method: String, field: String },
    #[error("\"{0}\" isn't an OSC address, or the start of one ending in \"/\"")]
    BadPrefix(String),
    #[error("its terms are unusable: {0}")]
    BadTerms(String),
    #[error("action \"{0}\" calls no method it has, or it has no field to set")]
    BadAction(String),
    #[error("condition \"{0}\" names no on/off or number field it has")]
    BadCondition(String),
    #[error("it declares more than {SECRETS_MAX} secret slots")]
    TooManySecrets,
    #[error("it declares more than {OSC_PREFIXES_MAX} OSC addresses to read or to write")]
    TooManyPrefixes,
    #[error("it declares more than {PAGES_MAX} pages")]
    TooManyPages,
    #[error("it declares more than {LOG_PREFIXES_MAX} log prefixes")]
    TooManyLogPrefixes,
    #[error("it declares more than {NET_GRANTS_MAX} network grants")]
    TooManyNetGrants,
    #[error(
        "Bluetooth grant {0} is one too many, repeats another, or names no service it may use"
    )]
    BadBtGrant(usize),
    #[error("network grant {at} (counted from 0) isn't valid: {why}")]
    BadNetGrant { at: usize, why: &'static str },
    #[error("\"{0}\" isn't a log prefix: some text of at most {LOG_PREFIX_MAX} bytes without control characters")]
    BadLogPrefix(String),
    #[error("@{0} declares more than {FIELDS_MAX} fields, {METHODS_MAX} methods, {SIGNALS_MAX} signals or {PARAMS_MAX} parameters to a method")]
    TooLarge(String),
    #[error("it packages more than {ICONS_MAX} icons")]
    TooManyIcons,
    #[error("icon \"{0}\" isn't a store key, repeats one, is over {ICON_MAX} bytes or reaches outside itself")]
    BadIcon(String),
}

/// Why the client refuses a call or a write.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum CheckError {
    #[error("no field \"{0}\"")]
    UnknownField(String),
    #[error("\"{0}\" is read-only")]
    ReadOnly(String),
    #[error("no method \"{0}\"")]
    UnknownMethod(String),
    #[error("no signal \"{0}\"")]
    UnknownSignal(String),
    #[error("{method} takes {arity} argument{}, not {got}", .arity.plural())]
    Arity {
        method: String,
        arity: Arity,
        got: usize,
    },
    #[error("\"{name}\" takes {expected:?}, not {got:?}")]
    Type {
        name: String,
        expected: Type,
        got: Type,
    },
    #[error("\"{0}\" takes a finite number")]
    NotFinite(String),
    #[error("\"{name}\" takes at most {max} bytes of text")]
    TooLong { name: String, max: usize },
    #[error("\"{name}\" takes at most {max} items")]
    TooMany { name: String, max: usize },
    #[error("\"{name}\" takes no key \"{key}\"")]
    Key { name: String, key: String },
    #[error("\"{name}\" takes {expected} items, not {got}")]
    Length {
        name: String,
        expected: usize,
        got: usize,
    },
}

/// Why the client refuses a command, in words ([`Command::check`]).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct CommandError(String);

/// How many arguments a method takes, from `min` to `max`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Arity {
    pub min: usize,
    pub max: usize,
}

impl Arity {
    pub fn accepts(self, args: usize) -> bool {
        (self.min..=self.max).contains(&args)
    }

    /// The ending of "argument" in a message: empty for exactly one.
    pub fn plural(self) -> &'static str {
        if (self.min, self.max) == (1, 1) {
            ""
        } else {
            "s"
        }
    }
}

impl std::fmt::Display for Arity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.min == self.max {
            write!(f, "{}", self.max)
        } else {
            write!(f, "{} to {}", self.min, self.max)
        }
    }
}

impl Method {
    /// How many arguments it takes. Optional parameters can be left out.
    pub fn arity(&self) -> Arity {
        let max = self.params.len();
        let trailing = self.params.iter().rev().take_while(|p| p.optional).count();
        Arity {
            min: max - trailing,
            max,
        }
    }
}

/// Whether `name` is an identifier: letters, digits and `_`, not starting with
/// a digit. ASCII only.
pub fn is_ident(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Whether `id` can name a page, a window or a modal: an identifier of at most
/// 64 bytes.
pub fn is_view_id(id: &str) -> bool {
    id.len() <= 64 && is_ident(id)
}

/// Whether `name` is a valid label: readable text of 1 to 64 bytes.
pub fn is_label(name: &str) -> bool {
    is_text_label(name, 64)
}

/// Whether `text` is readable ([`is_readable`]), not blank and at most `max`
/// bytes.
pub(crate) fn is_text_label(text: &str, max: usize) -> bool {
    text.len() <= max && !text.trim().is_empty() && text.chars().all(is_readable)
}

/// Whether `c` is visible in a line of text. Control characters, line breaks,
/// invisible characters and those that reorder text aren't.
pub fn is_readable(c: char) -> bool {
    !(c.is_control()
        || matches!(c,
            '\u{ad}' | '\u{61c}' | '\u{180e}' | '\u{200b}' | '\u{200e}' | '\u{200f}'
            | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}'
            | '\u{e0000}'..='\u{e0fff}'))
}

/// Whether `text` is one readable line of at most [`SUMMARY_MAX`] characters.
fn is_summary(text: &str) -> bool {
    text.chars().count() <= SUMMARY_MAX && is_text_label(text, text.len())
}

/// The longest label of a list item, in bytes.
pub const OPTION_LABEL_MAX: usize = 256;

/// Whether `name` is an identifier in capitals.
fn is_namespace_name(name: &str) -> bool {
    is_ident(name) && !name.chars().any(|c| c.is_ascii_lowercase())
}

/// Whether `prefix` is an OSC address, one followed by `/`, or `/` alone.
fn is_prefix(prefix: &str) -> bool {
    prefix == "/" || is_osc_address(prefix.strip_suffix('/').unwrap_or(prefix))
}

/// Whether `prefix` covers `addr`: every address under one that ends in `/`,
/// else that address only.
fn covers(prefix: &str, addr: &str) -> bool {
    match prefix.ends_with('/') {
        true => addr.starts_with(prefix),
        false => addr == prefix,
    }
}

const IDENT: &str = "letters, digits and `_`, not starting with a digit";
const CAPITALS: &str = "capitals, digits and `_`, not starting with a digit";
const KEY: &str =
    "at most 64 letters, digits and `_`, not starting with a digit, and no Windows device name";
const VIEW_ID: &str = "at most 64 letters, digits and `_`, not starting with a digit";
const LABEL: &str = "one line of 1 to 64 bytes of visible text";

/// Returns an error for `name`, which names a `what`, unless it is `valid`.
fn named(
    what: &'static str,
    name: &str,
    valid: bool,
    rule: &'static str,
) -> Result<(), ManifestError> {
    match valid {
        true => Ok(()),
        false => Err(ManifestError::BadName {
            what,
            name: name.to_owned(),
            rule,
        }),
    }
}

/// Whether `addr` is an OSC address of at most [`OSC_ADDR_MAX`] bytes, without
/// pattern characters or empty parts.
pub(crate) fn is_osc_address(addr: &str) -> bool {
    addr.len() <= OSC_ADDR_MAX
        && addr.strip_prefix('/').is_some_and(|parts| {
            parts.split('/').all(|part| {
                !part.is_empty()
                    && part
                        .bytes()
                        .all(|b| b.is_ascii_graphic() && !b"#*,?[]{}".contains(&b))
            })
        })
}

/// Whether `shape` can be used for a field or a parameter.
fn check_shape(name: &str, shape: &Shape) -> Result<(), ManifestError> {
    if *shape == Shape::None {
        return Err(ManifestError::Untyped(name.to_owned()));
    }
    if !shape.sound() || shape.depth() > DEPTH_MAX || shape.leaves() > VALUES_MAX {
        return Err(ManifestError::BadShape(name.to_owned()));
    }
    Ok(())
}

impl Manifest {
    pub fn validate(&self) -> Result<(), ManifestError> {
        named("name", &self.name, is_ident(&self.name), IDENT)?;
        named("author", &self.author, is_label(&self.author), LABEL)?;
        if let Some(ns) = &self.namespace {
            ns.validate()?;
        }
        if self.osc_read.len() > OSC_PREFIXES_MAX || self.osc_write.len() > OSC_PREFIXES_MAX {
            return Err(ManifestError::TooManyPrefixes);
        }
        if let Some(p) = self
            .osc_read
            .iter()
            .chain(&self.osc_write)
            .find(|p| !is_prefix(p))
        {
            return Err(ManifestError::BadPrefix(p.clone()));
        }
        if let Some(t) = &self.terms {
            let usable = is_label(&t.label)
                && (!t.inline.trim().is_empty() || !t.url.trim().is_empty())
                && t.inline.len() <= TERMS_INLINE_MAX
                && t.inline
                    .chars()
                    .all(|c| is_readable(c) || c.is_whitespace())
                && (t.url.trim().is_empty() || t.url.starts_with("https://"))
                && (t.sha256.is_empty()
                    || (t.sha256.len() == 64
                        && t.sha256
                            .chars()
                            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())));
            if !usable {
                return Err(ManifestError::BadTerms(t.label.clone()));
            }
        }
        if !self.description.is_empty() && !is_text_label(&self.description, DESCRIPTION_MAX) {
            return Err(ManifestError::BadDetail("description"));
        }
        let documented = self.documentation.starts_with("https://")
            && is_text_label(&self.documentation, DOCUMENTATION_MAX);
        if !self.documentation.is_empty() && !documented {
            return Err(ManifestError::BadDetail("documentation"));
        }
        if !self.license.is_empty() && !is_label(&self.license) {
            return Err(ManifestError::BadDetail("license"));
        }
        if self.docs.len() > DOCS_MAX {
            return Err(ManifestError::BadDetail("docs"));
        }
        if self.players && !self.game {
            return Err(ManifestError::PlayersWithoutGame);
        }
        let mut labels: Vec<&str> = Vec::new();
        for a in &self.actions {
            named("action label", &a.label, is_label(&a.label), LABEL)?;
            if labels.contains(&a.label.as_str()) {
                return Err(ManifestError::Duplicate(a.label.clone()));
            }
            labels.push(&a.label);
            let ns = self.namespace.as_ref();
            let sound = match &a.does {
                Does::Call(m) => ns.is_some_and(|n| n.methods.iter().any(|x| &x.name == m)),
                Does::Set => ns.is_some_and(|n| n.fields.iter().any(|f| f.writable)),
            };
            if !sound {
                return Err(ManifestError::BadAction(a.label.clone()));
            }
        }
        let mut labels: Vec<&str> = self
            .namespace
            .iter()
            .flat_map(|n| &n.signals)
            .map(|e| e.label.as_str())
            .collect();
        for c in &self.conditions {
            named("condition label", &c.label, is_label(&c.label), LABEL)?;
            if labels.contains(&c.label.as_str()) {
                return Err(ManifestError::Duplicate(c.label.clone()));
            }
            labels.push(&c.label);
            let comparable = self
                .namespace
                .as_ref()
                .and_then(|n| n.fields.iter().find(|f| f.name == c.field))
                .is_some_and(|f| matches!(f.shape, Shape::Bool | Shape::Number(_)));
            if !comparable {
                return Err(ManifestError::BadCondition(c.label.clone()));
            }
        }
        let mut pages: Vec<&str> = Vec::new();
        if self.pages.len() > PAGES_MAX {
            return Err(ManifestError::TooManyPages);
        }
        for page in &self.pages {
            named("page id", &page.id, is_view_id(&page.id), VIEW_ID)?;
            named("page title", &page.title, is_label(&page.title), LABEL)?;
            if pages.contains(&page.id.as_str()) {
                return Err(ManifestError::Duplicate(page.id.clone()));
            }
            pages.push(&page.id);
        }
        if self.secrets.len() > SECRETS_MAX {
            return Err(ManifestError::TooManySecrets);
        }
        if self.network.len() > NET_GRANTS_MAX {
            return Err(ManifestError::TooManyNetGrants);
        }
        for (at, grant) in self.network.iter().enumerate() {
            grant
                .check()
                .map_err(|why| ManifestError::BadNetGrant { at, why })?;
        }
        let mut found: Vec<&crate::BtFind> = Vec::new();
        for (i, g) in self.bluetooth.iter().enumerate() {
            if i >= crate::BT_GRANTS_MAX || !g.sound() || found.contains(&&g.find) {
                return Err(ManifestError::BadBtGrant(i));
            }
            found.push(&g.find);
        }
        if self.log_prefixes.len() > LOG_PREFIXES_MAX {
            return Err(ManifestError::TooManyLogPrefixes);
        }
        if let Some(p) = self.log_prefixes.iter().find(|p| !is_log_prefix(p)) {
            return Err(ManifestError::BadLogPrefix(p.clone()));
        }
        if self.icons.len() > ICONS_MAX {
            return Err(ManifestError::TooManyIcons);
        }
        let mut icons: Vec<&str> = Vec::new();
        for icon in &self.icons {
            if !is_store_key(&icon.name)
                || icons.contains(&icon.name.as_str())
                || icon.svg.len() > ICON_MAX
                || !icon_is_self_contained(&icon.svg)
            {
                return Err(ManifestError::BadIcon(icon.name.clone()));
            }
            icons.push(&icon.name);
        }
        let mut slots: Vec<&str> = Vec::new();
        for slot in &self.secrets {
            named("secret slot", slot, is_store_key(slot), KEY)?;
            if slots.contains(&slot.as_str()) {
                return Err(ManifestError::Duplicate(slot.clone()));
            }
            slots.push(slot);
        }
        Ok(())
    }

    pub fn has_secret(&self, slot: &str) -> bool {
        self.secrets.iter().any(|s| s == slot)
    }

    /// Whether a grant lets the user pick devices of `kind` for it.
    pub fn may_pick(&self, kind: &DeviceKind) -> bool {
        match kind {
            DeviceKind::Network(service) => self
                .network
                .iter()
                .any(|g| matches!(&g.to, NetTo::Device(s) if s == service)),
            DeviceKind::Bluetooth(find) => self.bluetooth.iter().any(|g| g.find == *find),
        }
    }

    pub fn has_page(&self, id: &str) -> bool {
        self.pages.iter().any(|p| p.id == id)
    }

    /// Whether it receives OSC messages for `addr`.
    pub fn reads(&self, addr: &str) -> bool {
        self.osc_read.iter().any(|p| covers(p, addr))
    }

    /// Whether it may send OSC messages to `addr`.
    pub fn writes(&self, addr: &str) -> bool {
        self.osc_write.iter().any(|p| covers(p, addr))
    }
}

impl Namespace {
    /// Checks the names, shapes and limits.
    pub fn validate(&self) -> Result<(), ManifestError> {
        named(
            "namespace",
            &self.name,
            is_namespace_name(&self.name),
            CAPITALS,
        )?;
        if self.fields.len() > FIELDS_MAX
            || self.methods.len() > METHODS_MAX
            || self.signals.len() > SIGNALS_MAX
            || self.methods.iter().any(|m| m.params.len() > PARAMS_MAX)
        {
            return Err(ManifestError::TooLarge(self.name.clone()));
        }
        let mut seen: Vec<&str> = Vec::new();
        let names = self
            .fields
            .iter()
            .map(|f| ("field", &f.name))
            .chain(self.methods.iter().map(|m| ("method", &m.name)))
            .chain(self.signals.iter().map(|e| ("signal", &e.name)));
        for (what, name) in names {
            named(what, name, is_ident(name), IDENT)?;
            if seen.contains(&name.as_str()) {
                return Err(ManifestError::Duplicate(name.clone()));
            }
            seen.push(name);
        }
        let summaries = self
            .fields
            .iter()
            .map(|f| (&f.name, &f.summary))
            .chain(self.methods.iter().map(|m| (&m.name, &m.summary)));
        for (name, summary) in summaries {
            if !summary.is_empty() && !is_summary(summary) {
                return Err(ManifestError::BadSummary(name.clone()));
            }
        }
        for f in &self.fields {
            check_shape(&f.name, &f.shape)?;
        }
        for e in &self.signals {
            named("signal label", &e.label, is_label(&e.label), LABEL)?;
            if e.payload != Shape::None {
                check_shape(&e.name, &e.payload)?;
            }
        }
        for m in &self.methods {
            let mut params: Vec<&str> = Vec::new();
            let mut optional = false;
            for p in &m.params {
                named("parameter", &p.name, is_ident(&p.name), IDENT)?;
                if params.contains(&p.name.as_str()) {
                    return Err(ManifestError::Duplicate(p.name.clone()));
                }
                params.push(&p.name);
                check_shape(&p.name, &p.shape)?;
                if !p.optional && optional {
                    return Err(ManifestError::RequiredAfterOptional {
                        method: m.name.clone(),
                        param: p.name.clone(),
                    });
                }
                optional |= p.optional;
            }
            let leaves = m.params.iter().map(|p| p.shape.leaves()).sum::<usize>();
            if leaves > VALUES_MAX {
                return Err(ManifestError::BadShape(m.name.clone()));
            }
            if !m.returns.sound()
                || m.returns.depth() > DEPTH_MAX
                || m.returns.leaves() > VALUES_MAX
            {
                return Err(ManifestError::BadShape(m.name.clone()));
            }
            if let Some(field) = m
                .moves
                .iter()
                .find(|name| !self.fields.iter().any(|f| f.writable && &f.name == *name))
            {
                return Err(ManifestError::MovesUnknown {
                    method: m.name.clone(),
                    field: field.clone(),
                });
            }
        }
        Ok(())
    }

    /// Checks a value that someone sets a field to, and clamps its numbers.
    pub fn check_write(&self, field: &str, value: Value) -> Result<Value, CheckError> {
        let f = self
            .fields
            .iter()
            .find(|f| f.name == field)
            .ok_or_else(|| CheckError::UnknownField(field.to_owned()))?;
        if !f.writable {
            return Err(CheckError::ReadOnly(field.to_owned()));
        }
        f.shape.check(&f.name, value)
    }

    /// Checks a value the extension sets a field to, and clamps its numbers.
    /// None is always allowed.
    pub fn check_published(&self, field: &str, value: Value) -> Result<Value, CheckError> {
        let f = self
            .fields
            .iter()
            .find(|f| f.name == field)
            .ok_or_else(|| CheckError::UnknownField(field.to_owned()))?;
        f.shape.check_result(&f.name, value)
    }

    /// Checks the value of a signal, and clamps its numbers. None is always
    /// allowed.
    pub fn check_signal(&self, name: &str, value: Value) -> Result<Value, CheckError> {
        let e = self
            .signals
            .iter()
            .find(|e| e.name == name)
            .ok_or_else(|| CheckError::UnknownSignal(name.to_owned()))?;
        e.payload.check_result(&e.name, value)
    }

    /// Whether a parameter uses list `list` ([`Param::options`]).
    pub fn picks_from(&self, list: &str) -> bool {
        self.methods
            .iter()
            .flat_map(|m| &m.params)
            .any(|p| p.options.as_deref() == Some(list))
    }

    /// Checks an item's data against every parameter that uses the list, and
    /// clamps its numbers.
    pub fn check_item(&self, list: &str, data: Value) -> Option<Value> {
        let mut value = Some(data);
        for p in self
            .methods
            .iter()
            .flat_map(|m| &m.params)
            .filter(|p| p.options.as_deref() == Some(list))
        {
            value = p.shape.check(&p.name, value?).ok();
        }
        value
    }

    /// Checks a method's reply. None is always allowed.
    pub fn check_reply(&self, method: &str, value: Value) -> Option<Value> {
        let m = self.methods.iter().find(|m| m.name == method)?;
        m.returns.check_result(&m.name, value).ok()
    }

    /// Checks the arguments of a call and clamps their numbers. Optional
    /// arguments that were left out become `Value::None`.
    pub fn check_call(&self, method: &str, args: Vec<Value>) -> Result<Vec<Value>, CheckError> {
        let m = self
            .methods
            .iter()
            .find(|m| m.name == method)
            .ok_or_else(|| CheckError::UnknownMethod(method.to_owned()))?;
        let arity = m.arity();
        if !arity.accepts(args.len()) {
            return Err(CheckError::Arity {
                method: method.to_owned(),
                arity,
                got: args.len(),
            });
        }
        let mut checked: Vec<Value> = m
            .params
            .iter()
            .zip(args)
            .map(|(p, v)| match v {
                Value::None if p.optional => Ok(Value::None),
                v => p.shape.check(&p.name, v),
            })
            .collect::<Result<_, _>>()?;
        checked.resize(m.params.len(), Value::None);
        Ok(checked)
    }
}

/// Returns an error saying `why`, unless `valid`.
fn expect(valid: bool, why: impl FnOnce() -> String) -> Result<(), CommandError> {
    match valid {
        true => Ok(()),
        false => Err(CommandError(why())),
    }
}

/// Checks a view shown under `id`: a page, or a window or modal with a title.
fn check_view(id: &str, title: Option<&str>, view: &Node) -> Result<(), CommandError> {
    expect(is_view_id(id), || {
        format!("the id {id:?} must be {VIEW_ID}")
    })?;
    if let Some(title) = title {
        expect(is_label(title), || {
            format!("the title {title:?} must be {LABEL}")
        })?;
    }
    expect(view.fits(), || {
        format!("the view of {id:?} is too large, or a part of it isn't valid")
    })
}

impl Command {
    /// Checks the command as the client does before it carries it out. The
    /// client ignores one that fails, and writes the reason to the extension's
    /// log.
    ///
    /// Use it in tests, on everything [`handle`](Extension::handle) returns. It
    /// doesn't cover what is answered with an error anyway, such as a request
    /// that no network grant allows.
    pub fn check(&self, manifest: &Manifest) -> Result<(), CommandError> {
        let name = &manifest.name;
        let no_namespace = || CommandError(format!("{name} declares no namespace"));
        let namespace = || manifest.namespace.as_ref().ok_or_else(no_namespace);
        let wrong = |e: CheckError| CommandError(e.to_string());
        let key = |key: &str| {
            expect(is_store_key(key), || {
                format!("the key {key:?} must be {KEY}")
            })
        };
        let secret = |slot: &str| {
            expect(manifest.has_secret(slot), || {
                format!("the manifest's `secrets` has no {slot:?}")
            })
        };
        match self {
            Command::Osc(message) => {
                let addr = &message.addr;
                expect(manifest.writes(addr), || {
                    format!("the manifest's `osc_write` doesn't cover {addr:?}")
                })?;
                expect(message.fits(), || {
                    format!("the OSC message to {addr:?} has a pattern, a number that isn't finite, or over {OSC_MESSAGE_MAX} bytes")
                })
            }
            Command::Field { name, value } => namespace()?
                .check_published(name, value.clone())
                .map(drop)
                .map_err(wrong),
            Command::Signal { name, value } => namespace()?
                .check_signal(name, value.clone())
                .map(drop)
                .map_err(wrong),
            Command::Page { page, view } => {
                expect(manifest.has_page(page), || {
                    format!("the manifest's `pages` has no {page:?}")
                })?;
                check_view(page, None, view)
            }
            Command::Window { id, title, view } | Command::Modal { id, title, view } => {
                check_view(id, Some(title), view)
            }
            Command::Mark { view, mark, .. } => expect(mark.finite(), || {
                format!("a mark on {view:?} has a number that isn't finite")
            }),
            Command::Store { key: at, value } => {
                key(at)?;
                expect(value.len() <= STORE_VALUE_MAX, || {
                    format!("the value of {at:?} is over {STORE_VALUE_MAX} bytes")
                })
            }
            Command::Load { key: at } | Command::Unstore { key: at } => key(at),
            Command::StoreSecret { slot, value } => {
                secret(slot)?;
                expect(value.len() <= SECRET_MAX, || {
                    format!("the secret {slot:?} is over {SECRET_MAX} bytes")
                })
            }
            Command::LoadSecret { slot } | Command::UnstoreSecret { slot } => secret(slot),
            Command::Options { list, items } => {
                expect(namespace()?.picks_from(list), || {
                    format!("no parameter has `options` {list:?}")
                })?;
                expect(items.len() <= OPTIONS_MAX, || {
                    format!("the list {list:?} has more than {OPTIONS_MAX} items")
                })?;
                let (mut keys, mut labels) = (HashSet::new(), HashSet::new());
                for Item { key, label } in items {
                    let item = || format!("item {key:?} ({label:?}) is left out of list {list:?}");
                    expect(is_store_key(key), || {
                        format!("{}: its key must be {KEY}", item())
                    })?;
                    expect(is_option_label(label), || {
                        format!(
                            "{}: its label must be one line of at most {OPTION_LABEL_MAX} bytes",
                            item()
                        )
                    })?;
                    expect(keys.insert(key) && labels.insert(label), || {
                        format!("{}: another has its key or label", item())
                    })?;
                }
                Ok(())
            }
            Command::PickDevices { kind, .. } => expect(manifest.may_pick(kind), || {
                format!("no grant of the manifest covers {kind:?}")
            }),
            Command::Notify {
                title,
                body,
                buttons,
                ..
            } => {
                expect(manifest.notifies, || {
                    "the manifest doesn't set `notifies`".to_owned()
                })?;
                expect(is_label(title), || {
                    format!("the notification's title {title:?} must be {LABEL}")
                })?;
                expect(body.len() <= NOTIFY_BODY_MAX, || {
                    format!("the notification's body is over {NOTIFY_BODY_MAX} bytes")
                })?;
                expect(buttons.len() <= NOTIFY_BUTTONS_MAX, || {
                    format!("the notification has more than {NOTIFY_BUTTONS_MAX} buttons")
                })?;
                expect(
                    buttons
                        .iter()
                        .all(|b| is_label(&b.id) && is_label(&b.label)),
                    || format!("the ids and labels of a notification's buttons must be {LABEL}"),
                )
            }
            Command::Status(status) => {
                expect(manifest.status, || {
                    "the manifest doesn't set `status`".to_owned()
                })?;
                let Some(status) = status else {
                    return Ok(());
                };
                expect(is_label(&status.label), || {
                    format!("the status {:?} must be {LABEL}", status.label)
                })?;
                if let Some(icon) = &status.icon {
                    expect(manifest.icons.iter().any(|i| i.name == *icon), || {
                        format!("the manifest's `icons` has no {icon:?}")
                    })?;
                }
                if let Some(page) = &status.page {
                    expect(manifest.has_page(page), || {
                        format!("the manifest's `pages` has no {page:?}")
                    })?;
                }
                Ok(())
            }
            Command::Fire { method, args, .. } => {
                expect(manifest.contacts, || {
                    "the manifest doesn't set `contacts`".to_owned()
                })?;
                let namespace = namespace()?;
                expect(
                    !namespace
                        .methods
                        .iter()
                        .any(|m| m.name == *method && !m.contacts),
                    || format!("the method {method:?} doesn't set `contacts`"),
                )?;
                namespace
                    .check_call(method, args.clone())
                    .map(drop)
                    .map_err(wrong)
            }
            _ => Ok(()),
        }
    }
}
