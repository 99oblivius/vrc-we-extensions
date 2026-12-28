`@CAMERA` moves VRChat's camera, changes its settings, and plays the tracks and
positions you save in the advanced camera.

## Position

`x`, `y` and `z` are where the camera is in the world, in meters. `pitch`,
`yaw` and `roll` are its angles, in degrees. Set any of them to move it.

```
set @CAMERA.y to @CAMERA.y + 0.5
set @CAMERA.yaw to 90
```

## Mode

`mode` is a number: 0 Off, 1 Photo, 2 Stream, 3 Emoji, 4 Multilayer, 5 Print,
6 Drone.

```
set @CAMERA.mode to 1
on @CAMERA.mode changes {
    set @filming to @CAMERA.mode is 2
}
```

## Moving and turning

`move_local(right, up, forward)` and `turn_local(pitch, yaw, roll)` move and
turn from the camera's point of view. `move_world(x, y, z)` and
`turn_world(pitch, yaw, roll)` use the world's directions. Distances are in
meters and angles in degrees.

```
run @CAMERA.move_local(0, 0, 1)      # a meter forward
run @CAMERA.turn_world(0, 45, 0)     # 45 degrees round
```

## Photos

`capture()` takes a photo. `capture_delayed()` takes one after VRChat's timer.
`close()` closes the camera.

```
set @CAMERA.mode to 1
wait 1s
run @CAMERA.capture()
```

## Settings

Each slider and switch of the camera is a field, such as `zoom`, `exposure` or
`green_screen`. The Reference below lists them all with their ranges.

```
set @CAMERA.zoom to 30
set @CAMERA.green_screen to true
```

VRChat doesn't always say what a setting is. A field shows the last value set
on this computer. Before you set one, it shows what VRChat reported when the
extension started, or the default. Contacts can read only the camera's position and mode.

## Tracks and positions

You make and name tracks and positions in the advanced camera. A script gets
them by name with `track(name)` and `position(name)`. If there is none with
that name, they return `none`.

`fly_to(pose, seconds)` flies to a position, and `fly_path(steps)` plays a
track:

```
run @CAMERA.fly_to(@CAMERA.position("Stage"), 3)
run @CAMERA.fly_path(@CAMERA.track("Intro"))
```

The script waits until the camera arrives. Use `launch` to go on without
waiting. `stop()` stops every flight and track.

`play_ended` is sent when one reaches its end, but not when it is stopped:

```
launch @CAMERA.fly_path(@CAMERA.track("Orbit"))
on @CAMERA.play_ended {
    run @CAMERA.capture()
}
```

`add_key()` adds the camera's position to the track selected in the advanced
camera.

## Making them in a script

A position is a map with `x`, `y`, `z`, `pitch`, `yaw` and `roll`:

```
set stage to @CAMERA.position("Stage")
set stage.y to stage.y + 1
run @CAMERA.fly_to(stage, 3)
```

A track is a list of steps. Each step is a map, and a key you leave out is 0:

```
set square to [
    {right: 1, yaw: 90, seconds: 1},
    {right: 1, yaw: 90, seconds: 1}
]
run @CAMERA.fly_path(square)
```

- `right`, `up`, `forward`: how far to move from the step before.
- `pitch`, `yaw`, `roll`: how far to turn.
- `seconds`: how long the step takes. 0 jumps there.
- `handle_leave`, `handle_arrive`: how curved the path is at the start and the
  end of the step. 0 is straight, 1 is smooth.
- `ramp_leave`, `ramp_arrive`: the speed at the start and the end of the step.
  -100 is a stop, 0 is even, 100 is the fastest. The step still takes the same
  time.

## Contacts

Everything except `track`, `position` and `add_key` also works on a contact
you control. This takes a photo with Amy's camera:

```
run @CAMERA.|Amy|.capture()
```
