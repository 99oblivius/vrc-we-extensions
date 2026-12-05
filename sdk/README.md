# vrc-we-sdk

The boundary between [vrc-WiredExpressions](https://github.com/99oblivius) and its extensions. It holds the types an extension declares itself with, the events it is sent, the commands it answers with, and the checks the client holds every one of them to.

It is data and validation only. No IO, no runtime, no client code. An extension compiles against exactly what the client enforces.

## The shape of one call

```
client                                   module (wasm32-unknown-unknown)
  |  Event (JSON) ------------------------>  Extension::handle
  |                                            |-> Vec<Command> (JSON)
  |  <-----------------------------------------+   the host carries them out
```

- The module exports two functions the host calls: `vrcwe_alloc(len) -> ptr` and `vrcwe_handle(ptr, len) -> packed`. `vrc_we_sdk::export!(YourType)` writes both, so a crate becomes an extension by implementing `Extension` and calling the macro.
- One event in, a list of commands out, per call. A module never blocks, never reads a clock, and opens nothing. Every effect is a command the host performs after checking it against the manifest.
- The module is a pure state machine. State that must survive a restart goes through `Command::Store`. State that must survive a reinstall lives in the client's keyring through `Command::StoreSecret`.
- A file pick is `Command::PickFile`: the person's choice arrives as `Event::Picked` with its name and bytes, at most `FILE_MAX`; `Command::SaveFile` writes what the module gives. A module never sees a path.
- A notification (`Command::Notify`) may carry up to `NOTIFY_BUTTONS_MAX` buttons. A press arrives as `Event::Ui` with an empty page and the button's id.

## What a module declares

`Manifest` is the whole surface. The client checks it before an install and holds every runtime call to it:

| Field | What it says |
|---|---|
| `name`, `author`, `version` | identity: the repository plus the name is the extension, and the author is shown |
| `namespace` | the Wex namespace it provides: fields (readable, some writable and shared), methods (callable from scripts and, if marked, from controllers), signals (what a rule can trigger on). A field's or a method's `summary` is the one line the script editor's hover and the docs reference show |
| `osc_read` / `osc_write` | the OSC address prefixes it receives and may send, never under `/avatar/` |
| `pages`, `actions`, `conditions` | its right-panel page, the actions a mapping offers, the conditions a rule can hold to |
| `secrets` | the keyring slots it may keep, by name |
| `notifies` | it may post notifications |
| `status` | it may show a line in the status bar |
| `game` | it reads the game facts (`Event::Game`): world, instance kind, worn avatar, armed profile |
| `players` | it also reads player names in `Game::players`; requires `game` |
| `description`, `documentation`, `license` | what its details show; `env!("CARGO_PKG_DESCRIPTION")`, `_HOMEPAGE` and `_LICENSE` declare them once |
| `docs` | its page in the client's Wex docs, in Markdown: how a script uses the namespace, with examples. The client adds the namespace's reference below it. `include_str!("docs.md")` keeps it beside the code |
| `network` | the hosts, ports and protocols it may reach, and what it may listen on |
| `log_prefixes` | the game-log lines it may read, which name players |
| `contacts` | it knows the contacts the person controls and may fire its contact methods on their copy |
| `icons` | packaged SVGs its views may draw |

Anything outside the manifest is refused at the boundary.

## Limits

Every count and size has a constant in this crate, and the client enforces it:

| Constant | Value | Bounds |
|---|---|---|
| `BOUNDARY_VERSION` | 9 | the boundary this SDK speaks |
| `TEXT_MAX` / `LIST_MAX` / `VALUES_MAX` | 4 KiB / 1024 / 16384 | a value or a map's key, a list or a map, one call's values |
| `FIELDS_MAX` / `METHODS_MAX` / `SIGNALS_MAX` / `PARAMS_MAX` | 256 / 256 / 64 / 16 | a namespace |
| `SUMMARY_MAX` | 50 characters | a field's or a method's summary |
| `ICONS_MAX` / `ICON_MAX` | 64 / 8 KiB | packaged SVGs |
| `OSC_PREFIXES_MAX` / `OSC_MESSAGE_MAX` | 16 / 4 KiB | OSC |
| `NET_GRANTS_MAX` / `NET_BODY_MAX` / `NET_OPEN_MAX` | 16 / 1 MiB / 16 | network |
| `STORE_KEYS_MAX` / `STORE_VALUE_MAX` / `STORE_MAX` | 1024 / 1 MiB / 64 MiB | the store |
| `SECRETS_MAX` / `SECRET_MAX` | 16 / 4 KiB | keyring |
| `FILE_MAX` / `FILE_NAME_MAX` | 512 KiB / 128 | a picked or saved file |
| `NOTIFY_BUTTONS_MAX` | 3 | buttons on a notification |
| `CALLS_MAX` / `CONTACT_CALLS_MAX` | 256 / 64 | calls in flight |

The client's sandbox adds what a module cannot lift: a memory cap, fuel slices between which other work runs, and one green thread per extension.

## Versioning

`BOUNDARY_VERSION` rises when a change could break a module built earlier, such as a removed field or a changed meaning. A manifest field raises it too, since an older client would store the manifest without it and refuse its own record once updated. Other new fields carry `#[serde(default)]` and leave it alone. A module built at `MIN_BOUNDARY` (8) or later still loads.

A repository's index states the oldest boundary it needs (`min_boundary`). The client refuses an extension newer than it can run, naming both.

## Views

A view is a tree of `Node`s. Each part is a struct with a `new` function and chainable setters, and converts into a `Node`:

```rust
use vrc_we_sdk::{col, row, Button, Frame, Scroll, Size, Surface, Text};

let side = Frame::new(col![Text::heading("Tracks"), "None yet."])
    .surface(Surface::Inset)
    .scroll(Scroll::Down)
    .width(Size::Px(224.0))
    .height(Size::Fill);
let view = col![
    row![side, Button::new("play", "Play").icon("play").primary().wide()].height(Size::Fill),
    Button::grid("mode", [("Photo", "photo"), ("Stream", "stream")], Some(0), 2),
]
.height(Size::Fill);
```

| Parts | Purpose |
|---|---|
| `Flow` (`row!`, `col!`), `Grid`, `Layers`, `Frame`, `Divider` | layout: rows and columns, grids, stacks, containers with padding, a background, scrolling or key bindings, and separators |
| `Text`, `Glyph`, `Status` | text, icons, status lines |
| `Button` | actions, chosen by its `Act`: press, choose one of several, hold, delete, copy, open a link |
| `Input`, `Number`, `Slider`, `Toggle`, `Choice` | input |
| `Plot` | 2D plots: curves, draggable points and lines, with axis marks, zoom and scrubbing |
| `Scene` | 3D scenes: paths, points and cameras |

Extensions choose roles (`Ink`, `Surface`, `ButtonKind`), and the client's theme decides how they look. A view fills its modal or window if its root has a `Fill` or `Share` height, and scrolls otherwise. `Command::Mark` moves a scene's camera or a plot's line without resending the view, at up to the tick rate.

Every part is `#[non_exhaustive]` and fields added later have defaults, so existing modules keep compiling and running.

## Files

| File | What lives there |
|---|---|
| `value.rs` | `Value`, `Type`, `Shape`, `Range`: what a field, a parameter or a result carries, and the limits a shape is held to |
| `manifest.rs` | `Manifest` and everything it declares: namespace, signal, field, method, param, action, condition, page, icon, contact |
| `node.rs` | the view tree (`Node` and its parts, `Mark`, `Key`) and the events widgets send back (`UiEvent`) |
| `osc.rs` | one OSC message in and out |
| `log.rs` | the game-log prefixes an extension may read |
| `event.rs` | what the client sends a module |
| `command.rs` | what a module answers with, and the values a rule or script reads |
| `net.rs` | grants, endpoints, bodies, headers |
| `validate.rs` | the rules: name and label predicates, `Manifest::validate`, `check_call`, `check_write`, shape checks |
| `lib.rs` | the `Extension` trait, `export!`, the boundary version, and the tests |

## Writing an extension

Start from [`template/`](../template). It has one namespace, one page, one action, one stored value, and tests. Then read [`extensions/camera/`](../extensions/camera) for a large surface (pages, a modal, OSC, a library in the store) and [`extensions/twitch/`](../extensions/twitch) for a networked one (OAuth, an EventSub socket, Helix calls).

The loop is the same for all three:

```bash
cargo wasm -p template          # build the module
cargo test -p template          # drive it with events, assert the commands
cargo run -p index -- --name vrc-we-extensions --out dist   # hash it into an index
```

## Requests

An event, a command or a shape your extension needs and the SDK lacks is a request worth making: [Shaping the SDK](../CONTRIBUTING.md#shaping-the-sdk).
