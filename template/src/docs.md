`@TEMPLATE` is a counter. Its page shows the count and has a button to reset
it.

## Counting

`add` adds to the count and returns the new one:

```
run @TEMPLATE.add(5)
set @shown to @TEMPLATE.count
```

`reset` is sent when someone presses Reset, with the count it had before:

```
on @TEMPLATE.reset > 10 {
    set @Cheer to true
}
```

## The switch

`armed` is the switch on the page. A script can set it too:

```
set @TEMPLATE.armed to true
```
