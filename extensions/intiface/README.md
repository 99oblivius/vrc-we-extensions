# intiface

Vibrates devices connected to [Intiface Central](https://intiface.com) from your mappings and scripts. Contacts you let control you can use it as well.

```
run @INTIFACE.vibrate(0.5, 2)            # every device, half strength, 2 seconds
run @INTIFACE.vibrate(1, 0.5, "Lush 3")  # one device
run @INTIFACE.stop()
```

## Setup

1. Install Intiface Central on the same computer, connect your devices in it, and start its server.
2. Install this extension. It connects on its own, and it doesn't matter which one you start first.

It uses port 12345 by default. If yours is different, change it in the extension's settings.

The status bar and the extension's page show how it's going:

| Status | Meaning |
|---|---|
| Not running | Intiface isn't running, or uses another port. The extension keeps trying |
| Connecting | It is connecting, or has lost the connection |
| Waiting for a device | Intiface is running, but no device is connected |
| Connected | Ready |
| Refused this client | Usually Intiface is too old. Update it, then press Reconnect |

## In scripts and mappings

| | |
|---|---|
| `vibrate(intensity, seconds, device)` | `intensity` is 0 to 1, `seconds` up to 300. Leave out `device` for all of them. Returns true when the time is up, or false if it couldn't run or something else took over |
| `stop()` | stops every device |
| `connected` | whether Intiface is running and has a device |
| `devices` | how many devices are connected |
| `level` | the strongest vibration running, 0 to 1 |

If two calls use the same device, the last one takes over.

## Limits and safety

**Strongest allowed** on the page limits every call, contacts included. If you lower it, anything already running gets lowered as well.

A device stops when:

- the time is up
- the script that started it is stopped
- someone presses stop
- the extension or the client closes or crashes (Intiface stops every device in that case)

If the client freezes without closing, a device can keep running. I recommend setting a ping limit in Intiface Central, so it stops every device when the client no longer responds.

## Source

| File | Contents |
|---|---|
| `manifest.rs` | the manifest |
| `lib.rs` | the connection (`linked`) and the calls (`vibrate`) |
| `protocol.rs` | the messages of the [Buttplug protocol](https://buttplug.io/docs/spec/), version 4 |
| `page.rs` | the page and the status line |

```bash
cargo wasm -p intiface
cargo test -p intiface
```
