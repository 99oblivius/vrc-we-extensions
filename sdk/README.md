# vrc-we-sdk

The Rust SDK for [vrc-WiredExpressions](https://github.com/99oblivius) extensions.

```rust
use vrc_we_sdk::prelude::*;

vrc_we_sdk::export!(Tasks<Hello>);

#[derive(Default)]
struct Hello;

impl App for Hello {
    fn manifest() -> Manifest {
        Manifest {
            name: "hello".into(),
            author: "you".into(),
            version: "1.0.0".into(),
            pages: vec![Page::new("main", "Hello")],
            ..Manifest::default()
        }
    }

    async fn start(cx: Cx<Self>) {
        for seconds in 0.. {
            cx.page("main", col![format!("Running for {seconds} s")]);
            cx.sleep(Duration::from_secs(1)).await;
        }
    }
}
```

- [GUIDE.md](GUIDE.md) explains how to set up and write an extension.
- [`examples/`](./examples) has a small extension for each feature.
- [`template/`](../template) is the one to copy when you start your own.
- `cargo doc -p vrc-we-sdk --open` lists every type.

## Build and install

```bash
cargo wasm -p template
```

In the client, open **Settings → Extensions → Install from file** and pick `target/wasm32-unknown-unknown/release/template.wasm`. After a new build, press the reload button in its row.

## The manifest

The manifest lists what your extension offers and what it can access. The user reads it before installing, and the client refuses anything that isn't in it.

What it offers:

| Field | What it's for |
|---|---|
| `name`, `author`, `version` | Who made it. The name must be unique in its repository |
| `description`, `documentation`, `license` | Shown in its details |
| `namespace` | What scripts use: `@NAME.field`, `@NAME.method()`, and signals to trigger on |
| `actions`, `conditions` | What the mapping editor offers |
| `pages`, `status` | Its pages, and a line in the status bar |
| `docs` | Its page in the client's script docs, in Markdown: `include_str!("docs.md")` |
| `icons` | SVGs its pages can show |
| `terms` | Terms to accept before installing |

What it can access:

| Field | Access |
|---|---|
| `osc_read`, `osc_write` | OSC addresses. `/input/` covers everything under it, `/input/Jump` only that address, and `/` all of them |
| `network` | Hosts and ports to connect to or listen on, and devices the user picks |
| `bluetooth` | Bluetooth Low Energy devices the user picks |
| `secrets` | Slots in the system keyring |
| `notifies` | Notifications |
| `game`, `players` | The world, instance and avatar, and the names of players |
| `log_prefixes` | Lines of VRChat's log |
| `contacts` | The contacts the user is controlling |

`..vrc_we_sdk::from_cargo!()` fills in the first two rows from `Cargo.toml`. `Namespace`, `Field`, `Method` and the others have a `new` with methods you can chain, and you can still write them out in full.

Please ask for as little as you can. With `NetTo::Any`, for example, the client has to ask the user about every new host.

## Limits

Every limit is a constant in this crate. These are the ones you're most likely to run into:

| What | Limit | Constant |
|---|---|---|
| Memory | 64 MiB | |
| Requests and connections open together (more wait for their turn) | 64 | `NET_OPEN_MAX` |
| Connections your listeners accepted | 64 | `NET_ACCEPTED_MAX` |
| One request, response or message | 1 MiB | `NET_BODY_MAX` |
| One stored value, and all of them | 1 MiB, 64 MiB | `STORE_VALUE_MAX`, `STORE_MAX` |
| One picked or saved file | 512 KiB | `FILE_MAX` |
| One text in a field or argument | 4 KiB | `TEXT_MAX` |
| Reply to a method that isn't a `coroutine` | 2 s | |

If a response can be over 1 MiB, open an `Endpoint::Http` and read it in chunks.

An extension that panics, or takes too long on one event, gets restarted. After three crashes in a minute it gets switched off.

## Pages

A page is a tree of widgets. Each one has a `new` with methods you can chain:

```rust
use vrc_we_sdk::prelude::*;

let tracks = Frame::new(col![Text::heading("Tracks"), "None yet."])
    .surface(Surface::Inset)
    .scroll(Scroll::Down)
    .width(Size::Px(224.0));

let page = row![tracks, Button::new("play", "Play").primary()].height(Size::Fill);
```

| Widgets | |
|---|---|
| Layout | `row!`, `col!`, `Grid`, `Layers`, `Frame`, `Divider` |
| Text | `Text`, `Glyph`, `Status` |
| Input | `Button`, `Input`, `Number`, `Slider`, `Toggle`, `Choice` |
| Drawing | `Plot` (2D), `Scene` (3D) |

A press arrives as `Event::Ui` with the button's id. Styles like `primary()` and `Surface::Inset` follow the client's theme.

If you animate a plot or a scene, use `cx.mark`. It moves a single item without sending the page again.

## Versions

Every build includes the `BOUNDARY_VERSION` it was made for. The client runs anything from `MIN_BOUNDARY` up to its own version, so extensions you already released keep working.

## Missing something?

[Ask for it!](../CONTRIBUTING.md#improving-the-sdk)
