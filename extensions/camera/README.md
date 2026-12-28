# camera

Moves VRChat's user camera, plays camera tracks and changes its settings.

```
set @CAMERA.mode to 1                              # photo mode
run @CAMERA.fly_to(@CAMERA.position("Stage"), 3)   # fly there in 3 seconds
run @CAMERA.capture()
```

There's also an editor for camera tracks with a 3D view and a timeline. You can open it from the extension's page.

## In scripts and mappings

| | |
|---|---|
| Position | `x`, `y`, `z` in meters, `pitch`, `yaw`, `roll` in degrees. Set them to move the camera |
| Mode and settings | `mode`, and a field for each of the camera's sliders and switches, such as `zoom` |
| Moving | `move_local`, `move_world`, `turn_local`, `turn_world` |
| Photos | `capture`, `capture_delayed`, `close` |
| Tracks and positions | `fly_path`, `fly_to`, `stop`, and `track(name)` and `position(name)` to read saved ones |
| Editing | `add_key` adds the camera's position to the selected track |
| Signal | `play_ended`, when a track or flight reaches its end |

You'll find examples for all of these in the [docs page](src/docs.md).

Contacts you let control you can use everything except `track`, `position` and `add_key`. In a script, `@CAMERA.|Amy|.capture()` takes a photo with Amy's camera.

The extension only sends and receives OSC under `/usercamera/`.

## Source

Have a look here for examples of pages, modals, OSC, contacts and storage.

| File | Contents |
|---|---|
| `lib.rs` | events, OSC and the camera's position |
| `manifest.rs` | the manifest |
| `motion.rs` | paths, speed and smoothing |
| `library.rs` | saved tracks and positions |
| `view.rs`, `widgets.rs`, `icons.rs` | the page and the editor |
| `tests.rs`, `tests/` | tests |

```bash
cargo wasm -p camera
cargo test -p camera
```
