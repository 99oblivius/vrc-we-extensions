# Writing an extension

An extension is a Rust library compiled to WebAssembly. It runs in a sandbox, so everything outside of it goes through the client: OSC, network, files, devices, and so on. The client only allows what your manifest asks for, and the user gets to read that before installing.

You write ordinary async Rust. Implement `App`, and `await` what you need.

## Set up

1. Install [Rust](https://rustup.rs) and [Git](https://git-scm.com).
2. Fork this repository on GitHub, and clone your fork:

   ```bash
   git clone https://github.com/<you>/vrc-we-extensions
   cd vrc-we-extensions
   ```

3. Copy the template. Every folder in `extensions/` gets built, so you don't need to add it to any list:

   ```bash
   cp -r template extensions/my_extension
   ```

4. Set `name`, `authors` and `description` in `extensions/my_extension/Cargo.toml`. In `src/lib.rs`, rename the namespace `TEMPLATE` and the page.
5. Build it. The first build takes longer since it also downloads Rust's WebAssembly target:

   ```bash
   cargo wasm -p my_extension
   ```

6. In the client, open **Settings → Extensions → Install from file** and pick `target/wasm32-unknown-unknown/release/my_extension.wasm`. If your name has a `-`, the file has a `_` there.

After a change, build again and press the reload button in your extension's row. The client only asks you again if the new build wants more access, has a different author or has new terms.

If the client says your extension needs a newer version, this branch is ahead of the released client. Check out the latest tag and start from there.

## Words you'll see

| Word | Meaning |
|---|---|
| Mapping | A trigger and the action it runs, made by the user in the client |
| Manifest | What your extension offers and what it can access |
| Namespace | Your name in scripts, like `@TEMPLATE` |
| Field | A value scripts can read, and set if you allow it: `@TEMPLATE.count` |
| Method | A function scripts can call: `@TEMPLATE.add(5)` |
| Signal | An event scripts and mappings can wait for: `on @TEMPLATE.reset` |
| Shape | The type of a field, parameter or signal, and its limits |
| Action, condition | Your entries in the mapping editor's lists |

## Small examples

Each file in [`examples/`](./examples) is a complete extension you can build and copy from:

| File | What it does |
|---|---|
| [`osc_input`](examples/osc_input.rs) | Jumps and walks through `/input/` |
| [`avatar_parameters`](examples/avatar_parameters.rs) | Reads and sets avatar parameters |
| [`saved_setting`](examples/saved_setting.rs) | Has a slider that keeps its value, and that scripts can set too |
| [`pick_list`](examples/pick_list.rs) | Has an action with a drop-down of your own items |
| [`notification`](examples/notification.rs) | Repeats a notification with a button |
| [`windows`](examples/windows.rs) | Opens a modal and a window |
| [`files`](examples/files.rs) | Opens and saves files |
| [`http`](examples/http.rs) | Asks a web API every minute |
| [`websocket`](examples/websocket.rs) | Stays connected to another program |
| [`secret`](examples/secret.rs) | Keeps an API key in the system keyring |
| [`lan_device`](examples/lan_device.rs) | Lets the user pick a device on their network |
| [`game`](examples/game.rs) | Follows the players in the instance, and VRChat's log |
| [`contacts`](examples/contacts.rs) | Calls the same extension on a contact's side |

For example, this builds `target/wasm32-unknown-unknown/release/examples/osc_input.wasm`:

```bash
cargo wasm -p vrc-we-sdk --example osc_input
```

## A complete extension

This one shows the heart rate from as many Bluetooth straps as you like. The user picks them with a button on its page.

```rust
use std::collections::HashMap;

use vrc_we_sdk::prelude::*;

vrc_we_sdk::export!(Tasks<Hearts>);

/// The struct is the extension's state.
#[derive(Default)]
struct Hearts {
    rate: f64,
    problem: String,
    /// One task for each strap, by its id.
    straps: HashMap<String, Task>,
}

fn heart_rate() -> BtFind {
    BtFind::Service("180d".into())
}

impl App for Hearts {
    /// Who made it, what it offers, and what it may use.
    fn manifest() -> Manifest {
        Manifest {
            name: "hearts".into(),
            author: "you".into(),
            version: "1.0.0".into(),
            namespace: Some(
                Namespace::new("HEART")
                    .field(Field::new("rate", Shape::number()).summary("Beats per minute")),
            ),
            pages: vec![Page::new("main", "Heart rate")],
            bluetooth: vec![BtGrant::service("180d")],
            ..Manifest::default()
        }
    }

    /// Runs when the client starts the extension.
    async fn start(_cx: Cx<Self>) {}

    /// Runs for button presses, script calls and the like.
    fn event(&mut self, cx: &Cx<Self>, event: Event) {
        match event {
            // Every strap picked so far, sent at the start and on each change.
            Event::Devices { list } => {
                self.straps.retain(|id, _| list.iter().any(|strap| strap.id == *id));
                for strap in list {
                    self.straps
                        .entry(strap.id.clone())
                        .or_insert_with(|| cx.spawn(|cx| follow(cx, strap)));
                }
            }
            Event::Ui {
                event: UiEvent::Pressed { .. },
                ..
            } => {
                let pick = cx.spawn(async |cx| {
                    cx.pick_devices(DeviceKind::Bluetooth(heart_rate())).await;
                });
                pick.detach();
            }
            _ => {}
        }
    }

    /// Runs after every event. Only what changed is sent.
    fn publish(&self, cx: &Cx<Self>) {
        cx.field("rate", self.rate);
        let view = col![
            format!("{} bpm", self.rate),
            self.problem.clone(),
            Button::new("pick", "Choose straps"),
        ];
        cx.page("main", view);
    }
}

/// Keeps one strap connected. Its task is dropped when the strap is removed,
/// which disconnects it.
async fn follow(cx: Cx<Hearts>, strap: Device) {
    loop {
        if let Err(error) = read(&cx, &strap).await {
            cx.with(|app| app.problem = error.to_string());
        }
        cx.sleep(Duration::from_secs(5)).await;
    }
}

async fn read(cx: &Cx<Hearts>, strap: &Device) -> Result<(), Error> {
    let strap = cx.open_bluetooth(strap).await?;
    let mut rate = strap.watch(BtId::new("180d", "2a37"));
    loop {
        if let Some(beats) = rate.next().await?.as_bytes().get(1) {
            cx.with(|app| app.rate = f64::from(*beats));
        }
    }
}
```

Scripts can now read `@HEART.rate`, and mappings can trigger on it.

In your own crate, end the manifest with `..vrc_we_sdk::from_cargo!()`. It fills in the name, author, version, description and license from `Cargo.toml`.

## OSC

Your extension can read and send any OSC address that its manifest names. That includes `/avatar/parameters/`, `/input/`, `/chatbox/`, `/usercamera/` and anything else VRChat adds.

```rust
use vrc_we_sdk::prelude::*;

fn manifest() -> Manifest {
    Manifest {
        osc_read: vec!["/avatar/parameters/".into()], // everything under it
        osc_write: vec!["/input/Jump".into()],        // this address alone
        ..Manifest::default()
    }
}

fn on_event<A: 'static>(cx: &Cx<A>, event: Event) {
    if let Event::Osc(message) = event {
        if message.parameter() == Some("MuteSelf") {
            cx.parameter("EarsDown", true); // /avatar/parameters/EarsDown
            cx.osc("/input/Jump", 1);
            cx.osc_message(OscMessage::new("/chatbox/input", "hi").arg(true));
        }
    }
}
```

A number without a decimal point is sent as an int, and one with a decimal point as a float. VRChat ignores a parameter of the wrong type.

When the user changes avatar, you receive `/avatar/change` with the avatar's id. If you send an avatar parameter, the user's own scripts and mappings see the change as well.

## State

Your struct holds the state, and all your tasks share it. Use `with` to borrow it, and `until` to wait for it to change:

```rust
use vrc_we_sdk::prelude::*;

struct Lamp {
    on: bool,
}

async fn blink(cx: Cx<Lamp>) {
    cx.with(|lamp| lamp.on = true);
    cx.until(|lamp| !lamp.on).await; // until an event or another task turns it off
}
```

You can't hold the borrow across an `await`, so you don't need any locks.

`event` and `publish` already borrow the state as `self`. Calling `cx.with` inside them panics.

## Running several tasks

`spawn` runs a task alongside the others. `join_all` waits for a whole list, and `race` for the first of two:

```rust
use vrc_we_sdk::prelude::*;

async fn check<A: 'static>(cx: Cx<A>, urls: Vec<String>) -> usize {
    let requests = urls.into_iter().map(|url| cx.http(HttpRequest::get(url)));
    let answers = join_all(requests).await; // all sent at the same time
    answers.iter().filter(|answer| answer.is_ok()).count()
}
```

`spawn` returns a `Task` that you can await for its result. **Dropping it cancels the task**, so keep it in your state, or call `.detach()` to let it run on its own.

## Connections

`open` returns a connection you can `send` on and `recv` from. It closes when you drop it.

```rust
use vrc_we_sdk::prelude::*;

async fn chat<A: 'static>(cx: &Cx<A>) -> Result<(), Error> {
    let conn = cx.open(Endpoint::ws("wss://chat.example.com")).await?;
    conn.send("hello");
    loop {
        // An error if nothing arrives for a minute, or once it has closed.
        let message = cx.timeout(Duration::from_secs(60), conn.recv()).await??;
        cx.signal("message", message.into_text());
    }
}
```

Your manifest needs to name where you connect: `network: vec![NetGrant::domain("chat.example.com", 443)]`. There are also `loopback`, `listen` and `connect`, and you can adjust each with `.udp()`, `.ports(from, to)` and `.self_signed()`.

You can take your time between two `recv`s. The client waits for you before it reads more, and no message gets lost.

There is no limit on how many requests you make in total. Up to 64 requests and connections can be open together, and any more wait for their turn.

To run a server, use `listen` and `accept`. If two tasks need the same connection, put it in an `Rc`.

## Network devices

The client looks for devices and shows them in a window, where the user picks one or more. Addresses can change, so ask for the current one before you connect:

```rust
use vrc_we_sdk::prelude::*;

async fn lamps<A: 'static>(cx: &Cx<A>) -> Result<(), Error> {
    for lamp in cx.pick_devices(DeviceKind::Network("_hue._tcp".into())).await {
        let at = cx.locate(&lamp).await?;
        let state = cx.http(HttpRequest::get(format!("http://{}/state", at.host))).await?;
        cx.signal("found", format!("{}: {}", lamp.name, state.status));
    }
    Ok(())
}
```

This needs `NetGrant::connect(NetTo::Device("_hue._tcp".into()), 80)` in your manifest.

If you ask again, the new devices are added to the ones already picked. `cx.devices()` gives you all of them.

## Script calls

When a script calls `@NAME.method()`, you receive an `Event::Call`. Reply right away with `cx.reply(id, value)`, or use `cx.answer` if it takes a while:

```rust
use vrc_we_sdk::prelude::*;

fn on_event<A: 'static>(cx: &Cx<A>, event: Event) {
    if let Event::Call { id, .. } = event {
        cx.answer(id, async |cx| {
            cx.sleep(Duration::from_secs(1)).await;
            true.into()
        });
    }
}
```

Add `.coroutine()` to a method that can take longer than two seconds. If the script stops waiting, your task is cancelled. Anything that must be switched off when that happens goes in a `Drop`.

## Other crates

You can use any crate that builds for `wasm32-unknown-unknown` and doesn't need a runtime. `futures` works well, for example, with its `select!`, channels and `FuturesUnordered`. The timers and sockets of `tokio` won't work.

## Finding problems

`cx.log` takes any text or error:

```rust
use vrc_we_sdk::prelude::*;

fn on_event<A: 'static>(cx: &Cx<A>, event: Event) {
    cx.log(format!("{event:?}"));
}
```

You can read your log in two places:

- In the client, in your extension's details under **Settings → Extensions**.
- In the terminal you started the client from, as `extension: my_extension: …`. On Windows, start the client with `--console`. Set the environment variable `RUST_LOG` to `off,extension=info` to only see extensions.

You'll also find every panic there with its file and line, and every command the client refused with the reason (a field that isn't in your manifest, for example).

The client keeps the last 500 lines in memory and never writes them to a file. If the same text comes several times in a row, it's shown once with a count (`×4`) and the time of the latest one. If you log too much in one go it skips some lines and tells you how many, so a loop that logs can't slow anything down. The log starts over when the extension is turned off, reloaded or installed again. A crash keeps it.

## Testing

`export!` already adds a test that checks your manifest, so `cargo test` is useful from the start.

You don't need the client for your own tests. Send events in and check the commands that come out:

```rust
use vrc_we_sdk::prelude::*;

#[derive(Default)]
struct Counter(f64);

impl App for Counter {
    fn manifest() -> Manifest {
        Manifest::default()
    }

    async fn start(cx: Cx<Self>) {
        let saved = cx.load("count").await.unwrap_or_default();
        cx.with(|app| app.0 = saved.parse().unwrap_or(0.0));
    }

    fn publish(&self, cx: &Cx<Self>) {
        cx.field("count", self.0);
    }
}

let mut app = Tasks::<Counter>::default();
app.handle(Event::Start);
let commands = app.handle(Event::Loaded {
    key: "count".into(),
    value: Some("3".into()),
});
assert_eq!(
    commands,
    [Command::Field { name: "count".into(), value: Value::Number(3.0) }]
);
```

## Without tasks

`App` is built on a simpler trait, `Extension`. It has one method that takes an `Event` and returns a list of `Command`s. It fits well if your extension follows a clock or OSC messages, and rarely waits for an answer.

## Share it

You can send someone your `.wasm` file, and they install it with **Install from file**.

If you want them to get updates, release it from your fork:

1. Add this to its `Cargo.toml`:

   ```toml
   [package.metadata.vrc-we]
   index = true
   disclosures = []
   ```

2. Raise `version` in the workspace's `Cargo.toml`, run `cargo test`, and commit (`Cargo.lock` included).
3. Turn on Actions in your fork, and push a tag with the same version, like `v1.8.0`.

The extensions that came with your fork aren't part of your release. You can leave their folders there to read and copy from, or delete the ones you don't need.

Others can then add your repository in **Settings → Extensions** with this address:

```text
https://github.com/<you>/vrc-we-extensions/releases/latest/download/index.json
```
