//! The Rust SDK for vrc-WiredExpressions extensions.
//!
//! Start with [`tasks`]: it is the guide, with examples. [`Manifest`] is what
//! an extension declares, and [`Node`] what its pages are made of.
//!
//! Underneath, the client sends an extension [`Event`]s and carries out the
//! [`Command`]s it returns ([`Extension`]). Both cross as JSON.

#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct Readme;

mod bluetooth;
mod command;
mod device;
mod event;
mod log;
mod manifest;
mod net;
mod node;
mod osc;
pub mod tasks;
mod validate;
mod value;

pub use bluetooth::*;
pub use command::*;
pub use device::*;
pub use event::*;
pub use log::*;
pub use manifest::*;
pub use net::*;
pub use node::*;
pub use osc::*;
pub use validate::*;
pub use value::*;

/// Everything an extension written with [`tasks`] uses:
/// `use vrc_we_sdk::prelude::*;`
pub mod prelude {
    pub use std::time::Duration;

    pub use crate::tasks::*;
    pub use crate::*;
}

/// Whether Windows reserves `name` for a device (`con`, `nul`, `com1`), in
/// upper or lower case. Pass a file name without its extension.
pub fn is_device_name(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    let numbered = (upper.starts_with("COM") || upper.starts_with("LPT"))
        && upper.len() == 4
        && upper.as_bytes()[3].is_ascii_digit();
    numbered || ["CON", "PRN", "AUX", "NUL"].contains(&upper.as_str())
}

/// The interface between the client and an extension.
///
/// Most extensions implement [`App`](tasks::App) instead, which builds on
/// this. Implement `Extension` directly for one that reacts to a clock or to
/// OSC messages and rarely waits for an answer.
pub trait Extension {
    /// What the extension is and what it may use.
    fn manifest(&self) -> Manifest;
    /// Handles one event and returns the commands to carry out, in order.
    fn handle(&mut self, event: Event) -> Vec<Command>;
}

/// The version of the interface this SDK builds for. A client older than this
/// refuses the extension.
///
/// It goes up when an older client or an older extension couldn't read
/// something new: an event, a command, a variant, or any manifest field.
pub const BOUNDARY_VERSION: u32 = 10;

/// The oldest version the client still runs.
pub const MIN_BOUNDARY: u32 = 8;

/// Exports `$ext` as the extension. It must implement [`Extension`] and
/// `Default`; for an [`App`](tasks::App), pass `Tasks<MyApp>`.
///
/// It writes these exports when building for `wasm32`:
///
/// | Export | Signature | |
/// |---|---|---|
/// | `vrcwe_version` | `() -> u32` | returns [`BOUNDARY_VERSION`] |
/// | `vrcwe_alloc` | `(len) -> ptr` | allocates a buffer for the next event |
/// | `vrcwe_manifest` | `() -> u64` | returns the [`Manifest`] |
/// | `vrcwe_handle` | `(ptr, len) -> u64` | takes an [`Event`], returns a `Vec<Command>` |
/// | `vrcwe_panic` | `() -> u64` | returns the message of a panic, as text, after one |
///
/// Values are JSON. A returned `u64` is `ptr << 32 | len` and stays valid
/// until the next call. `vrcwe_handle` frees the buffer it is given.
///
/// It also adds a test: `cargo test` fails if the client would refuse the
/// manifest, and says why.
#[macro_export]
macro_rules! export {
    ($ext:ty) => {
        #[cfg(test)]
        mod vrcwe_manifest {
            use super::*;

            #[test]
            fn the_client_accepts_the_manifest() {
                let extension = <$ext as ::core::default::Default>::default();
                if let Err(why) = $crate::Extension::manifest(&extension).validate() {
                    panic!("{why}");
                }
            }
        }

        #[cfg(not(target_arch = "wasm32"))]
        const _: ::core::marker::PhantomData<$ext> = ::core::marker::PhantomData;

        #[cfg(target_arch = "wasm32")]
        const _: () = {
            ::std::thread_local! {
                static EXTENSION: ::std::cell::RefCell<$ext> = {
                    $crate::__export::keep_panics();
                    ::std::cell::RefCell::new(<$ext as ::core::default::Default>::default())
                };
            }

            #[no_mangle]
            pub extern "C" fn vrcwe_version() -> u32 {
                $crate::BOUNDARY_VERSION
            }

            #[no_mangle]
            pub extern "C" fn vrcwe_alloc(len: u32) -> u32 {
                $crate::__export::alloc(len)
            }

            #[no_mangle]
            pub extern "C" fn vrcwe_manifest() -> u64 {
                EXTENSION.with(|e| $crate::__export::manifest(&*e.borrow()))
            }

            #[no_mangle]
            pub extern "C" fn vrcwe_handle(ptr: u32, len: u32) -> u64 {
                // SAFETY: the client passes a buffer `vrcwe_alloc` returned
                // for exactly `len` bytes, once.
                EXTENSION
                    .with(|e| unsafe { $crate::__export::handle(&mut *e.borrow_mut(), ptr, len) })
            }

            #[no_mangle]
            pub extern "C" fn vrcwe_panic() -> u64 {
                $crate::__export::panicked()
            }
        };
    };
}

/// What [`export!`] calls. Not for direct use.
#[cfg(target_arch = "wasm32")]
#[doc(hidden)]
pub mod __export {
    use std::cell::RefCell;

    use super::{Event, Extension};

    thread_local! {
        static REPLY: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
        /// The message of the last panic.
        static PANIC: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    }

    /// Where `bytes` are: `ptr << 32 | len`.
    fn packed(bytes: &[u8]) -> u64 {
        ((bytes.as_ptr() as usize as u64) << 32) | bytes.len() as u64
    }

    /// Keeps `bytes` until the next reply.
    fn reply(bytes: Vec<u8>) -> u64 {
        REPLY.with(|r| {
            let mut r = r.borrow_mut();
            *r = bytes;
            packed(&r)
        })
    }

    /// Keeps the message of a panic, for the client to read once it trapped.
    pub fn keep_panics() {
        std::panic::set_hook(Box::new(|info| {
            let mut text = info.to_string();
            text.truncate(super::cut_to(&text, super::LOG_TEXT_MAX).len());
            PANIC.with(|p| p.replace(text.into_bytes()));
        }));
    }

    pub fn panicked() -> u64 {
        PANIC.with(|p| packed(&p.borrow()))
    }

    pub fn alloc(len: u32) -> u32 {
        let buf = vec![0u8; len as usize].into_boxed_slice();
        Box::into_raw(buf).cast::<u8>() as usize as u32
    }

    pub fn manifest(ext: &impl Extension) -> u64 {
        reply(serde_json::to_vec(&ext.manifest()).expect("a manifest serializes"))
    }

    /// # Safety
    /// `ptr` is a buffer [`alloc`] returned for exactly `len` bytes, not
    /// yet taken back.
    pub unsafe fn handle(ext: &mut impl Extension, ptr: u32, len: u32) -> u64 {
        let input: Box<[u8]> = Box::from_raw(std::ptr::slice_from_raw_parts_mut(
            ptr as usize as *mut u8,
            len as usize,
        ));
        // An event this version can't read is the client's fault: the
        // panic traps, and the client counts a fault.
        let event: Event =
            serde_json::from_slice(&input).expect("an event of this boundary version");
        drop(input);
        reply(serde_json::to_vec(&ext.handle(event)).expect("commands serialize"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn number(name: &str, writable: bool, range: Option<Range>) -> Field {
        Field {
            name: name.into(),
            shape: Shape::Number(range),
            writable,
            shared: false,
            summary: String::new(),
        }
    }

    /// A list of up to `max` points of three numbers, each within ±10.
    fn path(max: usize) -> Shape {
        Shape::List {
            item: Box::new(Shape::Tuple(vec![
                Shape::Number(Some(Range::new(
                    -10.0, 10.0
                )));
                3
            ])),
            max,
        }
    }

    fn ns() -> Namespace {
        Namespace {
            name: "PROBE".into(),
            fields: vec![
                number("level", true, Some(Range::new(0.0, 1.0))),
                number("seen", false, None),
            ],
            methods: vec![
                Method {
                    name: "nudge".into(),
                    params: vec![Param {
                        name: "by".into(),
                        shape: Shape::Number(Some(Range::new(-2.0, 2.0))),
                        options: None,
                        optional: false,
                    }],
                    returns: Shape::None,
                    moves: vec!["level".into()],
                    coroutine: false,
                    contacts: false,
                    summary: String::new(),
                },
                Method {
                    name: "post".into(),
                    params: vec![
                        Param {
                            name: "to".into(),
                            shape: Shape::Text { max: 8 },
                            options: None,
                            optional: false,
                        },
                        Param {
                            name: "body".into(),
                            shape: Shape::Text { max: 8 },
                            options: None,
                            optional: true,
                        },
                        Param {
                            name: "tag".into(),
                            shape: Shape::Number(None),
                            options: None,
                            optional: true,
                        },
                    ],
                    returns: Shape::None,
                    moves: Vec::new(),
                    coroutine: false,
                    contacts: false,
                    summary: String::new(),
                },
            ],
            signals: vec![Signal {
                name: "bumped".into(),
                label: "Bumped".into(),
                payload: Shape::Number(None),
            }],
        }
    }

    fn manifest(namespace: Namespace) -> Manifest {
        Manifest {
            name: "probe".into(),
            author: "someone".into(),
            version: "0.1.0".into(),
            namespace: Some(namespace),
            osc_read: vec!["/probe/".into()],
            osc_write: vec!["/probe/".into()],
            pages: vec![Page {
                id: "main".into(),
                title: "Probe".into(),
            }],
            actions: vec![Action {
                label: "Nudge".into(),
                does: Does::Call("nudge".into()),
                in_macros: true,
            }],
            conditions: vec![Condition {
                label: "Level".into(),
                field: "level".into(),
            }],
            secrets: vec!["token".into()],
            notifies: false,
            bluetooth: Vec::new(),
            network: Vec::new(),
            log_prefixes: Vec::new(),
            icons: Vec::new(),
            terms: None,
            contacts: false,
            status: false,
            game: false,
            players: false,
            description: String::new(),
            documentation: String::new(),
            license: String::new(),
            docs: String::new(),
        }
    }

    #[test]
    fn its_details_are_optional_and_held_to_what_the_client_shows() {
        let with = |set: fn(&mut Manifest)| {
            let mut m = manifest(ns());
            set(&mut m);
            m.validate()
        };
        assert_eq!(with(|_| {}), Ok(()), "none is required");
        assert_eq!(
            with(|m| m.documentation = "https://example.org/docs".into()),
            Ok(())
        );
        assert_eq!(
            with(|m| m.documentation = "http://example.org/docs".into()),
            Err(ManifestError::BadDetail("documentation")),
            "a link the client wouldn't open"
        );
        assert_eq!(
            with(|m| m.description = "x".repeat(DESCRIPTION_MAX + 1)),
            Err(ManifestError::BadDetail("description"))
        );
        assert_eq!(
            with(|m| m.license = "x\ny".into()),
            Err(ManifestError::BadDetail("license"))
        );
        assert_eq!(with(|m| m.docs = "## Use\n\nx".repeat(100)), Ok(()));
        assert_eq!(
            with(|m| m.docs = "x".repeat(DOCS_MAX + 1)),
            Err(ManifestError::BadDetail("docs"))
        );
    }

    /// A summary is one hover line: counted in characters, not bytes.
    #[test]
    fn a_summary_is_one_line_of_at_most_its_characters() {
        let with = |set: fn(&mut Namespace)| {
            let mut n = ns();
            set(&mut n);
            n.validate()
        };
        assert_eq!(
            with(|n| n.fields[0].summary = "é".repeat(SUMMARY_MAX)),
            Ok(())
        );
        assert_eq!(
            with(|n| n.fields[0].summary = "x".repeat(SUMMARY_MAX + 1)),
            Err(ManifestError::BadSummary("level".into()))
        );
        assert_eq!(
            with(|n| n.methods[1].summary = "Posts\nit".into()),
            Err(ManifestError::BadSummary("post".into()))
        );
        assert_eq!(
            with(|n| n.methods[0].summary = " ".into()),
            Err(ManifestError::BadSummary("nudge".into()))
        );
    }

    #[test]
    fn a_status_crosses_serialized_and_a_view_holds_it_to_a_label() {
        let status = Status::new(Tone::Waiting, "Waiting")
            .icon("logo")
            .page("main");
        let command = Command::Status(Some(status.clone()));
        let text = serde_json::to_string(&command).unwrap();
        assert_eq!(serde_json::from_str::<Command>(&text).unwrap(), command);
        assert!(Node::Status(status.clone()).fits());
        let long = Status {
            label: "x".repeat(65),
            ..status
        };
        assert!(!Node::Status(long).fits(), "a status is one short line");
    }

    #[test]
    fn terms_need_a_label_and_a_place_to_read_them() {
        let mut m = manifest(ns());
        m.terms = Some(Terms {
            label: "Terms".into(),
            ..Terms::default()
        });
        assert!(matches!(m.validate(), Err(ManifestError::BadTerms(_))));
        m.terms = Some(Terms {
            label: "Terms".into(),
            url: "https://example.org/terms".into(),
            ..Terms::default()
        });
        assert!(m.validate().is_ok(), "https terms are usable");
        m.terms = Some(Terms {
            label: "Terms".into(),
            url: "http://example.org/terms".into(),
            ..Terms::default()
        });
        assert!(matches!(m.validate(), Err(ManifestError::BadTerms(_))));
    }

    #[test]
    fn what_a_person_agrees_to_reads_as_it_is() {
        for hidden in [
            '\u{202e}',
            '\u{2066}',
            '\u{200b}',
            '\u{2028}',
            '\u{e0041}',
            '\n',
        ] {
            let mut m = manifest(ns());
            m.description = format!("Reads no {hidden}messages");
            assert!(m.validate().is_err(), "{hidden:?} in a description");
            let mut m = manifest(ns());
            m.author = format!("so{hidden}meone");
            assert!(m.validate().is_err(), "{hidden:?} in a name");
        }
        let mut m = manifest(ns());
        let terms = |inline: &str| Terms {
            label: "Terms".into(),
            inline: inline.into(),
            ..Terms::default()
        };
        m.terms = Some(terms("One.\n\tTwo."));
        assert_eq!(m.validate(), Ok(()));
        m.terms = Some(terms("Data is \u{202e}tpek"));
        assert!(matches!(m.validate(), Err(ManifestError::BadTerms(_))));
        m.terms = None;
        m.description = "Emoji 👩‍🚀, accents é and 日本語 stay".into();
        assert_eq!(m.validate(), Ok(()));
    }

    #[test]
    fn a_bluetooth_grant_names_services_it_may_use_and_is_told_apart_by_what_it_finds() {
        let service = |s: &str| BtFind::Service(s.into());
        let grant = |find: BtFind, services: &[&str]| BtGrant {
            find,
            services: services.iter().map(|s| (*s).into()).collect(),
        };
        let with = |grants: Vec<BtGrant>| {
            let mut m = manifest(ns());
            m.bluetooth = grants;
            m.validate()
        };
        let heart = || grant(service("180D"), &["180f"]);
        assert_eq!(with(vec![heart()]), Ok(()));
        assert!(heart().names("0000180d-0000-1000-8000-00805f9b34fb"));
        assert!(!heart().names("180a") && !heart().names("nonsense"));
        let named = |name: &str, services| grant(BtFind::Name(name.into()), services);
        assert_eq!(with(vec![named("LVS-", &["180f"])]), Ok(()));
        for refused in [
            grant(service("1812"), &[]),
            grant(service("180d"), &["00001812-0000-1000-8000-00805F9B34FB"]),
            grant(service("180d"), &["fffd"]),
            grant(service("heart"), &[]),
            named("LVS-", &[]),
            named("", &["180f"]),
            named("a\u{202e}b", &["180f"]),
        ] {
            let shown = format!("{refused:?}");
            assert_eq!(
                with(vec![refused]),
                Err(ManifestError::BadBtGrant(0)),
                "{shown}"
            );
        }
        assert_eq!(
            with(vec![heart(), heart()]),
            Err(ManifestError::BadBtGrant(1))
        );
    }

    #[test]
    fn a_grant_without_self_signed_reads_and_writes_as_it_did_before_the_field() {
        let old = r#"{"what":"Connect","proto":"Tcp","to":"Any","ports":{"from":443,"to":443}}"#;
        let mut grant: NetGrant = serde_json::from_str(old).unwrap();
        assert!(!grant.self_signed);
        assert_eq!(serde_json::to_string(&grant).unwrap(), old);
        grant.self_signed = true;
        assert!(grant.check().is_ok());
        grant.proto = Proto::Udp;
        assert!(
            !grant.check().is_ok(),
            "only a TCP connection has a certificate"
        );
    }

    #[test]
    fn a_device_grant_names_a_service_of_its_own_transport() {
        let device = |what, proto, service: &str| NetGrant {
            what,
            proto,
            to: NetTo::Device(service.into()),
            ports: Ports::one(80),
            self_signed: false,
        };
        let (connect, listen) = (NetWhat::Connect, NetWhat::Listen);
        assert!(device(connect, Proto::Tcp, "_hue._tcp").check().is_ok());
        assert!(device(connect, Proto::Udp, "_osc._udp").check().is_ok());
        assert!(!device(connect, Proto::Udp, "_hue._tcp").check().is_ok());
        assert!(!device(listen, Proto::Tcp, "_hue._tcp").check().is_ok());
        for service in ["hue._tcp", "_hue", "_hue._tcp.local", "_._tcp", "_a b._tcp"] {
            assert!(
                !device(connect, Proto::Tcp, service).check().is_ok(),
                "{service}"
            );
        }
    }

    #[test]
    fn a_sound_manifest_validates() {
        assert_eq!(manifest(ns()).validate(), Ok(()));
    }

    #[test]
    fn an_optional_parameter_must_follow_every_required_one() {
        let mut n = ns();
        let post = n.methods.iter_mut().find(|m| m.name == "post").unwrap();
        post.params.rotate_left(1);
        let err = manifest(n).validate().unwrap_err();
        assert_eq!(
            err,
            ManifestError::RequiredAfterOptional {
                method: "post".into(),
                param: "to".into(),
            }
        );
        assert_eq!(
            err.to_string(),
            "post declares a required parameter \"to\" after an optional one"
        );
    }

    #[test]
    fn fields_and_methods_share_one_name_set() {
        let mut n = ns();
        n.methods[0].name = "level".into();
        assert_eq!(
            manifest(n).validate(),
            Err(ManifestError::Duplicate("level".into()))
        );
    }

    #[test]
    fn names_are_identifiers_and_the_namespace_is_in_capitals() {
        let mut n = ns();
        n.name = "Probe".into();
        assert!(matches!(
            manifest(n).validate(),
            Err(ManifestError::BadName { .. })
        ));
        let mut n = ns();
        n.fields[0].name = "two words".into();
        assert!(matches!(
            manifest(n).validate(),
            Err(ManifestError::BadName { .. })
        ));
        let mut m = manifest(ns());
        m.name = "pro-be".into();
        assert!(matches!(m.validate(), Err(ManifestError::BadName { .. })));
        let mut m = manifest(ns());
        m.author = " ".into();
        assert!(matches!(m.validate(), Err(ManifestError::BadName { .. })));
    }

    #[test]
    fn a_method_moves_only_writable_fields() {
        let mut n = ns();
        n.methods[0].moves = vec!["seen".into()];
        assert!(matches!(
            manifest(n).validate(),
            Err(ManifestError::MovesUnknown { .. })
        ));
    }

    #[test]
    fn ranges_and_tuples_are_never_empty() {
        let mut n = ns();
        n.fields[0].shape = Shape::Number(Some(Range::new(1.0, 0.0)));
        assert!(matches!(
            manifest(n).validate(),
            Err(ManifestError::BadShape(_))
        ));
        let mut n = ns();
        n.methods[0].params[0].shape = Shape::Number(Some(Range::new(f64::NAN, 1.0)));
        assert!(matches!(
            manifest(n).validate(),
            Err(ManifestError::BadShape(_))
        ));
        let text = || Shape::Text { max: 1 };
        for bad in [
            Shape::Tuple(Vec::new()),
            Shape::Record(Vec::new()),
            Shape::Record(vec![("a".into(), text()), ("a".into(), text())]),
            Shape::Record(vec![("a".into(), Shape::None)]),
            Shape::Map {
                value: Box::new(Shape::None),
                max: 1,
            },
        ] {
            let mut n = ns();
            n.methods[0].params[0].shape = bad;
            assert!(matches!(
                manifest(n).validate(),
                Err(ManifestError::BadShape(_))
            ));
        }
        let mut n = ns();
        n.fields[0].shape = Shape::None;
        assert!(matches!(
            manifest(n).validate(),
            Err(ManifestError::Untyped(_))
        ));
    }

    #[test]
    fn shapes_stay_within_the_ceilings() {
        let declare = |shape: Shape| {
            let mut n = ns();
            n.methods[0].params[0].shape = shape;
            manifest(n).validate()
        };
        assert_eq!(declare(path(LIST_MAX)), Ok(()));
        assert!(matches!(
            declare(path(LIST_MAX + 1)),
            Err(ManifestError::BadShape(_))
        ));
        assert_eq!(declare(Shape::Text { max: TEXT_MAX }), Ok(()));
        assert!(matches!(
            declare(Shape::Text { max: TEXT_MAX + 1 }),
            Err(ManifestError::BadShape(_))
        ));
        let deep = Shape::List {
            item: Box::new(path(2)),
            max: 2,
        };
        assert!(matches!(declare(deep), Err(ManifestError::BadShape(_))));
        let wide = Shape::List {
            item: Box::new(Shape::List {
                item: Box::new(Shape::Bool),
                max: LIST_MAX,
            }),
            max: LIST_MAX,
        };
        assert!(matches!(declare(wide), Err(ManifestError::BadShape(_))));
        let map = |value: Shape, max: usize| Shape::Map {
            value: Box::new(value),
            max,
        };
        assert_eq!(declare(map(Shape::Bool, LIST_MAX)), Ok(()));
        assert!(matches!(
            declare(map(Shape::Bool, LIST_MAX + 1)),
            Err(ManifestError::BadShape(_))
        ));
        assert!(
            matches!(declare(map(path(2), 2)), Err(ManifestError::BadShape(_))),
            "a map counts as a level of nesting"
        );
        let nines = Shape::List {
            item: Box::new(Shape::Tuple(vec![Shape::Bool; 9])),
            max: LIST_MAX,
        };
        assert_eq!(declare(nines.clone()), Ok(()));
        let mut n = ns();
        n.methods[0].params[0].shape = nines.clone();
        n.methods[0].params.push(Param {
            optional: false,
            name: "again".into(),
            shape: nines,
            options: None,
        });
        assert!(
            matches!(manifest(n).validate(), Err(ManifestError::BadShape(_))),
            "the values of all arguments count together"
        );
    }

    #[test]
    fn nested_values_are_checked_and_clamped() {
        let shape = path(2);
        let point = |a: f64| Value::List(vec![Value::Number(a); 3]);
        assert_eq!(
            shape.check("p", Value::List(vec![point(1.0), point(50.0)])),
            Ok(Value::List(vec![point(1.0), point(10.0)]))
        );
        assert_eq!(
            shape.check("p", Value::List(vec![point(0.0); 3])),
            Err(CheckError::TooMany {
                name: "p".into(),
                max: 2
            })
        );
        assert_eq!(
            shape.check(
                "p",
                Value::List(vec![Value::List(vec![Value::Number(0.0)])])
            ),
            Err(CheckError::Length {
                name: "p".into(),
                expected: 3,
                got: 1
            })
        );
        let texty = Value::List(vec![Value::List(vec![
            Value::Number(0.0),
            Value::Text("x".into()),
            Value::Number(0.0),
        ])]);
        assert!(matches!(
            shape.check("p", texty),
            Err(CheckError::Type { .. })
        ));
        let nan = Value::List(vec![point(f64::NAN)]);
        assert_eq!(
            shape.check("p", nan),
            Err(CheckError::NotFinite("p".into()))
        );
        assert_eq!(
            Shape::Text { max: 3 }.check("t", Value::Text("four".into())),
            Err(CheckError::TooLong {
                name: "t".into(),
                max: 3
            })
        );
    }

    /// A map is checked key by key: any key of its value's shape, or only
    /// a record's keys, each of its own shape; an entry holding none is left
    /// out.
    #[test]
    fn a_map_is_checked_by_its_keys_and_values() {
        let counts = Shape::Map {
            value: Box::new(Shape::Number(Some(Range::new(0.0, 10.0)))),
            max: 2,
        };
        let entry = |k: &str, v: Value| (k.to_owned(), v);
        assert_eq!(
            counts.check(
                "c",
                Value::Map(vec![
                    entry("a", Value::Number(50.0)),
                    entry("b", Value::None)
                ])
            ),
            Ok(Value::Map(vec![entry("a", Value::Number(10.0))]))
        );
        assert_eq!(
            counts.check("c", Value::Map(vec![entry("a", Value::Number(1.0)); 3])),
            Err(CheckError::TooMany {
                name: "c".into(),
                max: 2
            })
        );
        assert_eq!(
            counts.check(
                "c",
                Value::Map(vec![entry(&"k".repeat(TEXT_MAX + 1), Value::Number(1.0))])
            ),
            Err(CheckError::TooLong {
                name: "c".into(),
                max: TEXT_MAX
            })
        );
        assert!(matches!(
            counts.check("c", Value::List(Vec::new())),
            Err(CheckError::Type { .. })
        ));
        let chatter = Shape::Record(vec![
            ("name".into(), Shape::Text { max: 25 }),
            ("badges".into(), path(1)),
        ]);
        let named = Value::Map(vec![entry("name", Value::Text("amy".into()))]);
        assert_eq!(chatter.check("who", named.clone()), Ok(named));
        assert_eq!(
            chatter.check(
                "who",
                Value::Map(vec![entry("color", Value::Text("red".into()))])
            ),
            Err(CheckError::Key {
                name: "who".into(),
                key: "color".into()
            })
        );
        assert!(matches!(
            chatter.check("who", Value::Map(vec![entry("name", Value::Number(1.0))])),
            Err(CheckError::Type { .. })
        ));
    }

    #[test]
    fn a_published_value_or_a_reply_must_fit_its_declaration() {
        let n = ns();
        assert_eq!(
            n.check_published("level", Value::Number(5.0)),
            Ok(Value::Number(1.0))
        );
        assert!(n.check_published("level", Value::Text("x".into())).is_err());
        assert_eq!(n.check_published("level", Value::None), Ok(Value::None));
        assert!(n.check_published("nope", Value::Number(0.0)).is_err());
        assert_eq!(n.check_reply("nudge", Value::Number(1.0)), None);
        assert_eq!(n.check_reply("nudge", Value::None), Some(Value::None));
    }

    #[test]
    fn an_action_calls_a_method_it_has_or_sets_a_writable_field() {
        let mut m = manifest(ns());
        m.actions[0].does = Does::Call("poke".into());
        assert_eq!(m.validate(), Err(ManifestError::BadAction("Nudge".into())));
        let mut m = manifest(ns());
        m.actions[0].does = Does::Set;
        assert_eq!(m.validate(), Ok(()));
        let n = m.namespace.as_mut().unwrap();
        n.methods[0].moves.clear();
        n.fields.retain(|f| !f.writable);
        assert_eq!(m.validate(), Err(ManifestError::BadAction("Nudge".into())));
        let mut m = manifest(ns());
        m.actions.push(m.actions[0].clone());
        assert_eq!(m.validate(), Err(ManifestError::Duplicate("Nudge".into())));
    }

    #[test]
    fn signals_share_the_name_set_and_their_labels_with_conditions() {
        let mut n = ns();
        n.signals[0].name = "seen".into();
        assert_eq!(
            manifest(n).validate(),
            Err(ManifestError::Duplicate("seen".into()))
        );
        let mut m = manifest(ns());
        m.conditions[0].label = "Bumped".into();
        assert_eq!(m.validate(), Err(ManifestError::Duplicate("Bumped".into())));
        let mut n = ns();
        n.signals[0].payload = Shape::None;
        assert_eq!(manifest(n).validate(), Ok(()));
    }

    #[test]
    fn a_signals_payload_must_fit_its_declaration() {
        let n = ns();
        assert_eq!(
            n.check_signal("bumped", Value::Number(2.0)),
            Ok(Value::Number(2.0))
        );
        assert!(n.check_signal("bumped", Value::Text("x".into())).is_err());
        assert!(n.check_signal("seen", Value::Number(2.0)).is_err());
    }

    #[test]
    fn a_condition_compares_an_on_off_or_number_field_it_has() {
        let mut m = manifest(ns());
        m.conditions[0].field = "nope".into();
        assert_eq!(
            m.validate(),
            Err(ManifestError::BadCondition("Level".into()))
        );
        let mut m = manifest(ns());
        m.namespace.as_mut().unwrap().fields[0].shape = Shape::Text { max: 8 };
        assert_eq!(
            m.validate(),
            Err(ManifestError::BadCondition("Level".into()))
        );
        let mut m = manifest(ns());
        m.conditions.push(m.conditions[0].clone());
        assert_eq!(m.validate(), Err(ManifestError::Duplicate("Level".into())));
    }

    #[test]
    fn a_network_grant_names_where_it_reaches_and_broad_ones_are_told_apart() {
        let grant = |what, to, from, upto| NetGrant {
            what,
            proto: Proto::Tcp,
            to,
            ports: Ports { from, to: upto },
            self_signed: false,
        };
        let domain = |name: &str| NetTo::Domain {
            name: name.into(),
            lan: false,
        };
        let mut m = manifest(ns());
        m.network = vec![
            grant(NetWhat::Connect, NetTo::Loopback, 12345, 12345),
            grant(NetWhat::Connect, domain("api.twitch.tv"), 443, 443),
            grant(NetWhat::Connect, domain("*.lovense.club"), 30010, 30010),
            grant(
                NetWhat::Connect,
                NetTo::Lan("192.168.1.0/24".into()),
                8123,
                8123,
            ),
            grant(NetWhat::Connect, NetTo::Lan("*.local".into()), 80, 80),
            grant(NetWhat::Listen, NetTo::Loopback, 9000, 9010),
        ];
        assert_eq!(m.validate(), Ok(()));
        assert!(m.network.iter().all(|g| !g.broad()));
        for (i, bad) in [
            grant(NetWhat::Connect, domain("10.0.0.1"), 80, 80),
            grant(NetWhat::Connect, domain("printer.local"), 80, 80),
            grant(NetWhat::Connect, domain("bad_name.com"), 80, 80),
            grant(NetWhat::Listen, domain("api.twitch.tv"), 80, 80),
            grant(
                NetWhat::Connect,
                NetTo::Lan("192.168.1.0/33".into()),
                80,
                80,
            ),
            grant(NetWhat::Connect, NetTo::Loopback, 0, 80),
            grant(NetWhat::Connect, NetTo::Loopback, 90, 80),
        ]
        .into_iter()
        .enumerate()
        {
            let mut m = manifest(ns());
            m.network = vec![bad];
            let refused = m.validate();
            assert!(
                matches!(refused, Err(ManifestError::BadNetGrant { at: 0, .. })),
                "{i}"
            );
        }
        for broad in [
            grant(NetWhat::Connect, NetTo::Any, 80, 80),
            grant(NetWhat::Connect, NetTo::Lan("10.0.0.0/8".into()), 80, 80),
            grant(NetWhat::Connect, NetTo::Loopback, 1, u16::MAX),
            grant(NetWhat::Listen, NetTo::Lan("192.168.1.0/24".into()), 80, 80),
        ] {
            assert!(broad.broad(), "{broad:?}");
        }
    }

    #[test]
    fn bytes_cross_as_base64() {
        let data = Data::Bytes(vec![0, 1, 254, 255]);
        let json = serde_json::to_string(&data).unwrap();
        assert_eq!(json, r#"{"Bytes":"AAH+/w=="}"#);
        assert_eq!(serde_json::from_str::<Data>(&json).unwrap(), data);
    }

    #[test]
    fn cut_to_keeps_whole_characters() {
        assert_eq!(cut_to("héllo", 2), "h");
        assert_eq!(cut_to("héllo", 3), "hé");
        assert_eq!(cut_to("hi", 9), "hi");
    }

    #[test]
    fn log_prefixes_are_text_without_control_characters_and_few() {
        let mut m = manifest(ns());
        m.log_prefixes = vec!["[Behaviour] OnPlayerJoined ".into()];
        assert_eq!(m.validate(), Ok(()));
        assert!(m.reads_log("[Behaviour] OnPlayerJoined Amy (usr_1)"));
        assert!(!m.reads_log("[Behaviour] OnPlayerLeft Amy"));
        m.log_prefixes = vec!["a\nb".into()];
        assert_eq!(
            m.validate(),
            Err(ManifestError::BadLogPrefix("a\nb".into()))
        );
        m.log_prefixes = vec![String::new()];
        assert!(matches!(m.validate(), Err(ManifestError::BadLogPrefix(_))));
        m.log_prefixes = vec!["x".into(); LOG_PREFIXES_MAX + 1];
        assert_eq!(m.validate(), Err(ManifestError::TooManyLogPrefixes));
    }

    #[test]
    fn a_list_items_data_fits_the_parameters_picking_from_it() {
        let mut n = ns();
        n.methods[0].params[0].options = Some("levels".into());
        assert_eq!(
            n.check_item("levels", Value::Number(5.0)),
            Some(Value::Number(2.0)),
            "clamped as a call would be"
        );
        assert_eq!(n.check_item("levels", Value::Text("x".into())), None);
        assert_eq!(
            n.check_item("other", Value::Bool(true)),
            Some(Value::Bool(true)),
            "a list no parameter picks from"
        );
    }

    #[test]
    fn an_icon_draws_from_itself_alone() {
        let ok = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><defs><linearGradient id="g"/></defs><path fill="url(#g)" d="M0 0h16v16z"/><use href="#g"/></svg>"##;
        assert!(icon_is_self_contained(ok));
        for bad in [
            r#"<svg><image href="/dev/zero"/></svg>"#,
            r#"<svg><IMAGE xlink:href="a.png"/></svg>"#,
            r#"<svg><use href = 'other.svg#a'/></svg>"#,
            r##"<svg><filter><feImage href="#a"/></filter></svg>"##,
            r#"<svg><rect fill="url( 'file:///etc/x')"/></svg>"#,
            r#"<svg><style>@import "x.css";</style></svg>"#,
            r#"<!DOCTYPE svg [<!ENTITY x SYSTEM "file:///etc/passwd">]><svg/>"#,
            r#"<svg><script>1</script></svg>"#,
            r#"<svg><foreignObject/></svg>"#,
            r#"<svg><a href="data:text/plain,x"/></svg>"#,
        ] {
            assert!(!icon_is_self_contained(bad), "{bad}");
        }
    }

    #[test]
    fn a_manifests_icons_are_few_named_small_and_self_contained() {
        let mut m = manifest(ns());
        let icon = |name: &str, svg: &str| Icon {
            name: name.into(),
            svg: svg.into(),
        };
        m.icons = vec![icon("play", "<svg/>"), icon("stop", "<svg/>")];
        assert_eq!(m.validate(), Ok(()));
        m.icons.push(icon("play", "<svg/>"));
        assert_eq!(m.validate(), Err(ManifestError::BadIcon("play".into())));
        m.icons = vec![icon("no good", "<svg/>")];
        assert!(matches!(m.validate(), Err(ManifestError::BadIcon(_))));
        m.icons = vec![icon("big", &"x".repeat(ICON_MAX + 1))];
        assert!(matches!(m.validate(), Err(ManifestError::BadIcon(_))));
        m.icons = vec![icon("far", r#"<svg><image href="a.png"/></svg>"#)];
        assert!(matches!(m.validate(), Err(ManifestError::BadIcon(_))));
        m.icons = (0..=ICONS_MAX)
            .map(|i| icon(&format!("i{i}"), "<svg/>"))
            .collect();
        assert_eq!(m.validate(), Err(ManifestError::TooManyIcons));
    }

    /// A view with a scene "s" and a plot "t", each inside other parts.
    fn drawn() -> Node {
        let scene = Scene::new("s")
            .paths(vec![Path3::new(
                vec![[0.0; 3]; 2],
                Stroke::new(Ink::Accent, 2.0),
            )])
            .points(vec![Point3::new([0.0; 3]).label("1")])
            .cameras(vec![[[0.0; 3], [0.0, 0.0, 1.0], [0.0, 1.0, 0.0]]]);
        let plot = Plot::new(
            "t",
            Axis::new(0.0, 4.0).marks(Marks::Round("s".into())),
            Axis::new(0.0, 1.0).marks(Marks::At(vec![(0.5, "even".into())])),
        )
        .push(Curve::new(
            [0.0; 2],
            vec![Piece::Cubic([1.0, 0.0], [2.0, 1.0], [4.0, 1.0])],
            Stroke::new(Ink::Accent, 2.0),
        ))
        .push(Point::new([0.0; 2]).drag(Drag::default().along_y(0.0, Some(1.0))))
        .push(Line::new(None, Stroke::new(Ink::Marked, 2.0)));
        row![
            Frame::new(col![scene, Text::heading("a")])
                .surface(Surface::Inset)
                .scroll(Scroll::Down),
            Node::Layers(vec![plot.into(), "over".into()]),
        ]
        .into()
    }

    #[test]
    fn a_mark_moves_its_own_kind_on_its_own_id_only() {
        let camera = [[1.0, 2.0, 3.0], [0.0, 0.0, 1.0], [0.0, 1.0, 0.0]];
        let mut view = drawn();
        let before = view.clone();
        assert!(!view.mark("s", &Mark::Line(0, Some(1.0))), "another kind");
        assert!(!view.mark("x", &Mark::Camera(0, camera)), "another id");
        assert!(!view.mark("s", &Mark::Camera(1, camera)), "another camera");
        assert!(!view.mark("t", &Mark::Line(1, Some(1.0))), "another line");
        assert_eq!(view, before);
        assert!(view.mark("s", &Mark::Camera(0, camera)));
        assert!(!view.mark("s", &Mark::Camera(0, camera)), "no change");
        assert!(view.mark("t", &Mark::Line(0, Some(0.5))));
        let (mut pose, mut line) = (None, None);
        view.each(&mut |n| match n {
            Node::Scene(s) => pose = Some(s.cameras[0]),
            Node::Plot(p) => {
                line = p.items.iter().find_map(|i| match i {
                    Drawn::Line(l) => l.at,
                    _ => None,
                })
            }
            _ => {}
        });
        assert_eq!((pose, line), (Some(camera), Some(0.5)));
        assert!(!Mark::Line(0, Some(f32::NAN)).finite());
        assert!(!Mark::Camera(0, [[f32::INFINITY; 3]; 3]).finite());
        assert!(Mark::Line(0, None).finite());
    }

    #[test]
    fn a_view_reads_back_as_it_was_and_without_what_it_leaves_as_usual() {
        let view = drawn();
        let sent = serde_json::to_string(&view).expect("a view serializes");
        let back: Node = serde_json::from_str(&sent).expect("a view reads");
        assert_eq!(back, view);
        // What a module built before a field was added sends.
        let bare: Node = serde_json::from_str(
            r#"{"Flow": {"children": [{"Button": {"id": "go"}}, {"Text": {"text": "a"}}]}}"#,
        )
        .expect("a view reads without what it leaves out");
        assert_eq!(
            bare,
            row![Button::new("go", ""), Text::new("a").ink(Ink::Plain)].into()
        );
    }

    #[test]
    fn a_views_numbers_are_finite_ordered_and_within_the_limits() {
        assert!(drawn().fits());
        let axis = || Axis::new(0.0, 1.0);
        let plot = |item: Drawn| Plot::new("t", axis(), axis()).push(item);
        let stroke = Stroke::new(Ink::Plain, 1.0);
        let fits = |part: Node| part.fits();
        let nan = f32::NAN;
        assert!(!fits(Plot::new("t", Axis::new(1.0, 1.0), axis()).into()));
        assert!(!fits(
            Plot::new(
                "t",
                axis(),
                axis().marks(Marks::At(vec![(nan, "a".into())]))
            )
            .into()
        ));
        for bad in [
            Drawn::Point(Point::new([nan, 0.0])),
            Drawn::Point(Point::new([0.0; 2]).drag(Drag::default().along_x(1.0, Some(0.0)))),
            Drawn::Curve(Curve::new([0.0; 2], vec![Piece::Line([0.0, nan])], stroke)),
            Drawn::Curve(Curve::new(
                [0.0; 2],
                vec![Piece::Cubic([0.0; 2], [nan, 0.0], [1.0; 2])],
                stroke,
            )),
            Drawn::Line(Line::new(Some(nan), stroke)),
            Drawn::Line(Line::new(None, Stroke::new(Ink::Plain, nan))),
        ] {
            assert!(!fits(plot(bad.clone()).into()), "{bad:?}");
        }
        let long = Curve::new(
            [0.0; 2],
            vec![Piece::Line([1.0; 2]); VIEW_NODES_MAX],
            stroke,
        );
        assert!(!fits(plot(long.into()).into()), "a piece counts as a node");
        let scene = |points: Vec<[f32; 3]>| Scene::new("s").paths(vec![Path3::new(points, stroke)]);
        assert!(!fits(scene(vec![[nan, 0.0, 0.0]]).into()));
        assert!(!fits(scene(vec![[0.0; 3]; VIEW_NODES_MAX]).into()));
        assert!(!fits(
            scene(Vec::new()).hint("x".repeat(TEXT_MAX + 1)).into()
        ));
        for bad in [nan, -1.0, PX_MAX + 1.0] {
            assert!(!fits(Frame::new("a").padding(bad).into()), "{bad}");
            assert!(!fits(Frame::new("a").width(Size::Px(bad)).into()), "{bad}");
            assert!(!fits(row!["a"].gap(bad).into()), "{bad}");
        }
        assert!(!fits(
            Frame::new(Node::Layers(vec!["x".repeat(TEXT_MAX + 1).into()])).into()
        ));
        let dragged = |at: f64| UiEvent::Dragged {
            id: "t".into(),
            index: 0,
            at,
            value: 1.0,
            done: true,
        };
        assert!(dragged(1.0).fits());
        assert!(!dragged(f64::INFINITY).fits());
    }

    #[test]
    fn a_slider_needs_an_ordered_range_above_0_by_ratio_and_a_hold_key_a_bindable_one() {
        let slider = |min: f64, max: f64, log: bool| {
            Node::from(Slider::new("speed", "Speed", (min, max), Some(1.0)).log(log)).fits()
        };
        assert!(slider(0.01, 100.0, true));
        assert!(slider(-1.0, 1.0, false));
        assert!(!slider(0.0, 100.0, true), "a ratio from 0");
        assert!(!slider(5.0, 5.0, false));
        assert!(!slider(0.0, f64::INFINITY, false));
        let hold = |key| Node::from(Button::hold("forward", "up", "Forward", Some(key))).fits();
        for key in [
            Key::Char('w'),
            Key::Char('7'),
            Key::Space,
            Key::Shift,
            Key::Left,
        ] {
            assert!(hold(key), "{key:?}");
        }
        for key in [
            Key::Char('W'),
            Key::Char('é'),
            Key::Char(' '),
            Key::Char('\u{1b}'),
        ] {
            assert!(!hold(key), "{key:?}");
            let frame = Frame::new("").keys(vec![(key, "forward".to_owned())]);
            assert!(!Node::from(frame).fits(), "{key:?}");
        }
        assert!(UiEvent::Wheel { lines: -2.5 }.fits());
        assert!(!UiEvent::Wheel { lines: f64::NAN }.fits());
    }

    #[test]
    fn significant_keeps_the_leading_figures_at_any_scale() {
        for (value, want) in [
            (0.01234, 0.012),
            (2.5, 2.5),
            (3.125, 3.1),
            (38.4, 38.0),
            (360.0, 360.0),
            (99.6, 100.0),
            (-1.25, -1.3),
            (0.0, 0.0),
        ] {
            let got = significant(value, 2);
            assert!((got - want).abs() < 1e-12, "{value}: {got}");
        }
        assert!(significant(f64::NAN, 2).is_nan());
    }

    #[test]
    fn an_item_has_a_store_key_and_a_label() {
        let item = |key: &str, label: &str| Item {
            key: key.into(),
            label: label.into(),
        };
        assert!(item("track_1", "Orbit").fits());
        assert!(!item("track 1", "Orbit").fits());
        assert!(!item("con", "Orbit").fits(), "a Windows device name");
        assert!(!item("track_1", " ").fits());
        assert!(!item("track_1", "a\nb").fits());
    }

    #[test]
    fn an_imported_label_is_numbered_past_the_taken_ones() {
        let taken = ["Orbit", "Orbit (2)"];
        assert_eq!(unique_label("Pan", |l| taken.contains(&l)), "Pan");
        assert_eq!(unique_label("Orbit", |l| taken.contains(&l)), "Orbit (3)");
        let long = "é".repeat(OPTION_LABEL_MAX);
        let numbered = unique_label(&long, |l| l == cut_to(&long, OPTION_LABEL_MAX));
        assert!(numbered.len() <= OPTION_LABEL_MAX && numbered.ends_with(" (2)"));
    }

    #[test]
    fn a_ui_event_fits_only_within_the_limits() {
        let text = |n| UiEvent::Text {
            id: "name".into(),
            value: "x".repeat(n),
        };
        assert!(text(TEXT_MAX).fits());
        assert!(!text(TEXT_MAX + 1).fits());
        assert!(!UiEvent::Number {
            id: "n".into(),
            value: f64::NAN
        }
        .fits());
    }

    #[test]
    fn text_is_found_at_any_depth() {
        assert!(Value::List(vec![Value::List(vec![Value::Text("a".into())])]).holds_text());
        assert!(!Value::List(vec![Value::Number(1.0)]).holds_text());
        assert!(Shape::Tuple(vec![Shape::Bool, Shape::Text { max: 1 }]).holds_text());
        assert!(!path(4).holds_text());
        // A map's keys are text; a record's are the manifest's own.
        assert!(Value::Map(vec![("k".into(), Value::Number(1.0))]).holds_text());
        assert!(!Value::Map(Vec::new()).holds_text());
        assert!(Shape::Map {
            value: Box::new(Shape::Bool),
            max: 1
        }
        .holds_text());
        assert!(!Shape::Record(vec![("k".into(), Shape::Bool)]).holds_text());
    }

    #[test]
    fn an_osc_address_is_literal_and_whole() {
        for bad in [
            "",
            "//",
            "probe/",
            "/a//b/",
            "/*/",
            "/{avatar,x}/",
            "/a b/",
            "/caf\u{e9}/",
        ] {
            let mut m = manifest(ns());
            m.osc_write = vec![bad.into()];
            assert_eq!(
                m.validate(),
                Err(ManifestError::BadPrefix(bad.into())),
                "{bad}"
            );
        }
    }

    #[test]
    fn a_namespace_is_held_to_its_fields_methods_and_parameters() {
        let mut n = ns();
        n.fields
            .extend((n.fields.len()..FIELDS_MAX).map(|i| number(&format!("f{i}"), false, None)));
        assert_eq!(n.validate(), Ok(()));
        n.fields.push(number("one_more", false, None));
        assert_eq!(n.validate(), Err(ManifestError::TooLarge("PROBE".into())));
        let mut n = ns();
        let method = n.methods[0].clone();
        n.methods = (0..=METHODS_MAX)
            .map(|i| Method {
                name: format!("m{i}"),
                moves: Vec::new(),
                ..method.clone()
            })
            .collect();
        assert_eq!(n.validate(), Err(ManifestError::TooLarge("PROBE".into())));
        let mut n = ns();
        let param = n.methods[0].params[0].clone();
        n.methods[0].params = (0..=PARAMS_MAX)
            .map(|i| Param {
                optional: false,
                name: format!("p{i}"),
                ..param.clone()
            })
            .collect();
        assert_eq!(n.validate(), Err(ManifestError::TooLarge("PROBE".into())));
    }

    #[test]
    fn a_manifest_names_at_most_sixteen_prefixes_each_way() {
        let mut m = manifest(ns());
        m.osc_read = (0..OSC_PREFIXES_MAX).map(|i| format!("/p{i}/")).collect();
        assert_eq!(m.validate(), Ok(()));
        m.osc_write = (0..=OSC_PREFIXES_MAX).map(|i| format!("/p{i}/")).collect();
        assert_eq!(m.validate(), Err(ManifestError::TooManyPrefixes));
    }

    #[test]
    fn an_osc_message_fits_with_a_literal_address_finite_numbers_and_its_size() {
        let message = |addr: &str, args: Vec<OscArg>| OscMessage {
            addr: addr.into(),
            args,
        };
        let pose = message("/usercamera/Pose", vec![OscArg::Float(0.5); 6]);
        assert_eq!(pose.encoded_len(), 20 + 8 + 24);
        assert!(pose.fits());
        for addr in [
            "/usercamera/*",
            "/usercamera//Pose",
            "/usercamera/",
            "usercamera",
            "/a b",
        ] {
            assert!(!message(addr, Vec::new()).fits(), "{addr}");
        }
        assert!(!message("/a", vec![OscArg::Float(f32::NAN)]).fits());
        assert!(!message("/a", vec![OscArg::Float(f32::INFINITY)]).fits());
        assert!(!message("/a", vec![OscArg::Text("a\0b".into())]).fits());
        let edge = OSC_MESSAGE_MAX - 4 - 4;
        assert!(message("/a", vec![OscArg::Text("x".repeat(edge - 1))]).fits());
        assert!(!message("/a", vec![OscArg::Text("x".repeat(edge))]).fits());
        let long = format!("/{}", "a".repeat(OSC_ADDR_MAX));
        assert!(!message(&long, Vec::new()).fits());
    }

    #[test]
    fn a_store_key_is_a_short_identifier_and_never_a_windows_device() {
        assert!(is_store_key("library") && is_store_key(&"k".repeat(64)));
        for key in [
            "con",
            "Nul",
            "aux",
            "PRN",
            "com1",
            "LPT9",
            "a.b",
            "../escape",
            "a/b",
            "",
            &"k".repeat(65),
        ] {
            assert!(!is_store_key(key), "{key}");
        }
        assert!(is_store_key("com10") && is_store_key("console"));
    }

    #[test]
    fn pages_are_few_with_short_ids_and_label_titles() {
        let page = |id: &str, title: &str| Page {
            id: id.into(),
            title: title.into(),
        };
        let mut m = manifest(ns());
        m.pages = (0..PAGES_MAX)
            .map(|i| page(&format!("p{i}"), "Page"))
            .collect();
        assert_eq!(m.validate(), Ok(()));
        m.pages.push(page("one_more", "Page"));
        assert_eq!(m.validate(), Err(ManifestError::TooManyPages));
        for (id, title) in [(&*"p".repeat(65), "Page"), ("p", ""), ("p", "two\nlines")] {
            m.pages = vec![page(id, title)];
            assert!(m.validate().is_err(), "{id:?} {title:?}");
        }
    }

    #[test]
    fn page_ids_are_unique_identifiers() {
        let mut m = manifest(ns());
        m.pages.push(m.pages[0].clone());
        assert_eq!(m.validate(), Err(ManifestError::Duplicate("main".into())));
        let mut m = manifest(ns());
        m.pages[0].id = "two words".into();
        assert!(matches!(m.validate(), Err(ManifestError::BadName { .. })));
        assert!(manifest(ns()).has_page("main"));
    }

    #[test]
    fn players_need_the_game_grant() {
        let mut m = manifest(ns());
        m.players = true;
        assert_eq!(m.validate(), Err(ManifestError::PlayersWithoutGame));
        m.game = true;
        assert_eq!(m.validate(), Ok(()));
    }

    #[test]
    fn an_osc_address_covers_what_is_under_it_or_itself_alone() {
        let mut m = manifest(ns());
        assert!(m.reads("/probe/value"));
        assert!(!m.reads("/prober/value"));
        assert!(m.writes("/probe/value"));
        assert!(!m.writes("/avatar/parameters/value"));
        m.osc_write = vec!["/avatar/parameters/value".into()];
        assert!(m.writes("/avatar/parameters/value"));
        assert!(
            !m.writes("/avatar/parameters/value2") && !m.writes("/avatar/parameters/value/x"),
            "an address without the last slash is that one alone"
        );
        m.osc_write = vec!["/".into()];
        assert_eq!(m.validate(), Ok(()));
        assert!(m.writes("/input/Jump"), "a slash alone is every address");
    }

    #[test]
    fn a_command_the_client_refuses_says_why() {
        let m = manifest(ns());
        let refused = |command: Command| command.check(&m).unwrap_err().to_string();
        let field = |name: &str, value: Value| Command::Field {
            name: name.into(),
            value,
        };
        assert_eq!(field("level", 0.5.into()).check(&m), Ok(()));
        assert_eq!(refused(field("levle", 0.5.into())), "no field \"levle\"");
        assert_eq!(
            refused(field("level", "high".into())),
            "\"level\" takes Number, not Text"
        );
        assert_eq!(
            refused(Command::Osc(OscMessage::new("/input/Jump", true))),
            "the manifest's `osc_write` doesn't cover \"/input/Jump\""
        );
        assert_eq!(
            refused(Command::Page {
                page: "mian".into(),
                view: col!["x"].into(),
            }),
            "the manifest's `pages` has no \"mian\""
        );
        assert_eq!(
            refused(Command::Status(None)),
            "the manifest doesn't set `status`"
        );
    }

    #[test]
    fn a_write_is_typed_finite_and_clamped() {
        let n = ns();
        assert_eq!(
            n.check_write("level", Value::Number(3.0)),
            Ok(Value::Number(1.0))
        );
        assert_eq!(
            n.check_write("seen", Value::Number(0.5)),
            Err(CheckError::ReadOnly("seen".into()))
        );
        assert_eq!(
            n.check_write("nope", Value::Number(0.5)),
            Err(CheckError::UnknownField("nope".into()))
        );
        assert!(matches!(
            n.check_write("level", Value::Bool(true)),
            Err(CheckError::Type { .. })
        ));
        assert_eq!(
            n.check_write("level", Value::Number(f64::INFINITY)),
            Err(CheckError::NotFinite("level".into()))
        );
    }

    #[test]
    fn a_call_is_counted_typed_and_clamped() {
        let n = ns();
        assert_eq!(
            n.check_call("nudge", vec![Value::Number(-5.0)]),
            Ok(vec![Value::Number(-2.0)])
        );
        assert!(matches!(
            n.check_call("nudge", vec![]),
            Err(CheckError::Arity {
                arity: Arity { min: 1, max: 1 },
                got: 0,
                ..
            })
        ));
        assert!(matches!(
            n.check_call("nudge", vec![Value::None]),
            Err(CheckError::Type { .. })
        ));
        assert_eq!(
            n.check_call("poke", vec![]),
            Err(CheckError::UnknownMethod("poke".into()))
        );
    }

    #[test]
    fn too_few_arguments_name_the_accepted_range() {
        let n = ns();
        let err = n.check_call("post", vec![]).unwrap_err();
        assert_eq!(err.to_string(), "post takes 1 to 3 arguments, not 0");
        let err = n.check_call("nudge", vec![]).unwrap_err();
        assert_eq!(
            err.to_string(),
            "nudge takes 1 argument, not 0",
            "an exact arity keeps its exact wording"
        );
    }

    #[test]
    fn a_call_may_leave_out_trailing_optional_arguments() {
        let n = ns();
        let to = Value::Text("amy".into());
        assert_eq!(
            n.check_call("post", vec![to.clone()]),
            Ok(vec![to.clone(), Value::None, Value::None])
        );
        assert_eq!(
            n.check_call("post", vec![to.clone(), Value::Text(String::new())]),
            Ok(vec![to.clone(), Value::Text(String::new()), Value::None]),
            "an empty value supplied is text, not an omission"
        );
        assert_eq!(
            n.check_call(
                "post",
                vec![to.clone(), Value::Text("hi".into()), Value::Number(2.0)]
            ),
            Ok(vec![
                to.clone(),
                Value::Text("hi".into()),
                Value::Number(2.0)
            ])
        );
        assert!(matches!(
            n.check_call("post", vec![]),
            Err(CheckError::Arity {
                arity: Arity { min: 1, max: 3 },
                got: 0,
                ..
            })
        ));
        assert!(matches!(
            n.check_call(
                "post",
                vec![
                    to.clone(),
                    Value::Text("hi".into()),
                    Value::Number(2.0),
                    Value::None
                ]
            ),
            Err(CheckError::Arity {
                arity: Arity { min: 1, max: 3 },
                got: 4,
                ..
            })
        ));
        assert!(matches!(
            n.check_call("post", vec![Value::Number(1.0)]),
            Err(CheckError::Type { .. })
        ));
    }

    #[test]
    fn a_call_may_leave_out_every_optional_argument() {
        let mut n = ns();
        n.methods.push(Method {
            name: "paint".into(),
            params: vec![
                Param {
                    name: "color".into(),
                    shape: Shape::Text { max: 8 },
                    options: None,
                    optional: true,
                },
                Param {
                    name: "alpha".into(),
                    shape: Shape::Number(Some(Range::new(0.0, 1.0))),
                    options: None,
                    optional: true,
                },
            ],
            returns: Shape::None,
            moves: Vec::new(),
            coroutine: false,
            contacts: false,
            summary: String::new(),
        });
        assert_eq!(
            n.check_call("paint", vec![]),
            Ok(vec![Value::None, Value::None]),
            "every optional argument is padded, not only the last"
        );
    }

    #[test]
    fn a_checked_call_passes_the_check_again() {
        let n = ns();
        let once = n
            .check_call("post", vec![Value::Text("amy".into())])
            .expect("a call with its optional left out");
        assert_eq!(n.check_call("post", once.clone()), Ok(once));
    }

    #[test]
    fn events_and_commands_cross_serialized() {
        let event = Event::Call {
            id: 7,
            method: "nudge".into(),
            args: vec![
                Value::Number(1.5),
                Value::List(vec![Value::Text("a".into())]),
            ],
            from: Some(Contact {
                id: "c1".into(),
                label: "Amy".into(),
            }),
        };
        let json = serde_json::to_string(&event).unwrap();
        assert_eq!(serde_json::from_str::<Event>(&json).unwrap(), event);
        let command = Command::Osc(OscMessage {
            addr: "/probe/value".into(),
            args: vec![OscArg::Float(0.5), OscArg::Int(2), OscArg::Bool(true)],
        });
        let json = serde_json::to_string(&command).unwrap();
        assert_eq!(serde_json::from_str::<Command>(&json).unwrap(), command);
        let m = manifest(ns());
        let json = serde_json::to_string(&m).unwrap();
        assert_eq!(serde_json::from_str::<Manifest>(&json).unwrap(), m);
    }

    #[test]
    fn secret_slots_are_store_keys_declared_once_and_few() {
        let mut m = manifest(ns());
        assert_eq!(m.validate(), Ok(()));
        assert!(m.has_secret("token") && !m.has_secret("other"));
        m.secrets.push("token".into());
        assert_eq!(m.validate(), Err(ManifestError::Duplicate("token".into())));
        m.secrets = vec!["../token".into()];
        let refused = m.validate().unwrap_err().to_string();
        assert!(
            refused.starts_with("the secret slot \"../token\" isn't valid"),
            "it says which part and which rule: {refused}"
        );
        m.secrets = (0..=SECRETS_MAX).map(|i| format!("s{i}")).collect();
        assert_eq!(m.validate(), Err(ManifestError::TooManySecrets));
        let mut json = serde_json::to_value(manifest(ns())).unwrap();
        json.as_object_mut().unwrap().remove("secrets");
        let older: Manifest = serde_json::from_value(json).unwrap();
        assert!(
            older.secrets.is_empty(),
            "a manifest from before secrets declares none"
        );
    }

    #[test]
    fn a_manifest_from_before_the_docs_page_declares_none() {
        let mut json = serde_json::to_value(manifest(ns())).unwrap();
        json.as_object_mut().unwrap().remove("docs");
        let older: Manifest = serde_json::from_value(json).unwrap();
        assert!(
            older.docs.is_empty(),
            "a manifest from before the docs page has none"
        );
    }

    #[test]
    fn a_view_fits_within_its_nodes_and_depth() {
        let column = |n: usize| Node::from(Flow::col(vec!["x".into(); n]));
        assert!(column(VIEW_NODES_MAX - 1).fits());
        assert!(!column(VIEW_NODES_MAX).fits());
        let choice: Node = Choice::new("l", vec!["row".into(); VIEW_NODES_MAX], None).into();
        assert!(!choice.fits(), "a choice's options count as nodes");
        let nest = |depth: usize| (1..depth).fold(Node::from("x"), |n, _| row![n].into());
        assert!(nest(VIEW_DEPTH_MAX).fits());
        assert!(!nest(VIEW_DEPTH_MAX + 1).fits());
    }

    #[test]
    fn a_views_text_is_held_per_string_and_in_all() {
        let text = |n: usize| Node::from("x".repeat(n));
        assert!(text(TEXT_MAX).fits());
        assert!(!text(TEXT_MAX + 1).fits());
        let column = |n: usize| Node::from(Flow::col(vec![text(TEXT_MAX); n]));
        assert!(column(VIEW_TEXT_MAX / TEXT_MAX).fits());
        assert!(!column(VIEW_TEXT_MAX / TEXT_MAX + 1).fits());
        let copy = |n: usize| Node::from(Button::copy("Copy", "x".repeat(n)));
        assert!(copy(VIEW_COPY_MAX).fits(), "a copy text isn't shown");
        assert!(!Node::from(col![copy(VIEW_COPY_MAX), copy(1)]).fits());
    }

    #[test]
    fn a_list_is_one_a_parameter_picks_from() {
        let mut n = ns();
        assert!(!n.picks_from("levels"));
        n.methods[0].params[0].options = Some("levels".into());
        assert!(n.picks_from("levels") && !n.picks_from("other"));
    }
}
