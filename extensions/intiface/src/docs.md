`@INTIFACE` vibrates the devices connected to Intiface Central on this
computer. You can start Intiface's server before or after the client, and the
extension connects on its own.

## Vibrating

`vibrate(intensity, seconds)` vibrates every device. `intensity` goes from 0
to 1, and `seconds` up to 300. To use one device only, add its name as shown
on the Intiface page.

```
run @INTIFACE.vibrate(0.5, 2)
run @INTIFACE.vibrate(1, 0.5, "Lush 3")
```

The script waits until the time is up. Use `launch` to go on without waiting.

If two calls use the same device, the last one takes over:

```
launch @INTIFACE.vibrate(0.3, 10)
wait 2s
run @INTIFACE.vibrate(0.8, 1)    # takes over, and ends after a second
```

`vibrate` returns true when its time is up. It returns false if it couldn't
run, or if `stop` or a later call ended it.

`stop()` stops every device:

```
on @stop_all is true {
    run @INTIFACE.stop()
}
```

## Patterns

Call `vibrate` several times to make a pattern:

```
repeat 3 times {
    run @INTIFACE.vibrate(1, 0.5)
    wait 0.5s
}
```

Or follow a value that changes:

```
every 1s until @done is true {
    launch @INTIFACE.vibrate(@level_in, 1)
}
```

## Fields

- `connected`: whether Intiface is running and has a device.
- `devices`: how many devices are connected.
- `level`: the strongest vibration running, from 0 to 1.

```
if @INTIFACE.connected is true {
    run @INTIFACE.vibrate(0.4, 1)
}
on @INTIFACE.devices changes {
    set @toys to @INTIFACE.devices
}
```

## Limits

**Strongest allowed** on the Intiface page limits every call, from scripts,
actions and contacts. If you lower it, anything already running gets lowered as
well.

Stopping a script stops what it started. If the extension or the client
closes, Intiface stops every device.

## Contacts

`vibrate` and `stop` also work on a contact you control:

```
run @INTIFACE.|Amy|.vibrate(0.5, 2)
```

A contact who controls you can do the same with your devices, up to your own
Strongest allowed.
