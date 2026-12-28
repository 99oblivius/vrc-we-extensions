`@TWITCH` reacts to what happens on your Twitch channel, and sends messages,
polls, clips and more. Sign in on the Twitch page first.

## Reacting to events

Every event is a signal. An `on` block runs each time it happens:

```
on @TWITCH.followed {
    set @wave to true
}
```

Most signals carry a value you can compare:

```
on @TWITCH.raided >= 10 {
    run @TWITCH.chat("{@TWITCH.user_name} raided with {@TWITCH.viewers}!")
}
```

- `chatted`: the message.
- `redeemed`: the title of the channel point reward.
- `subscribed`: the tier, 1000, 2000 or 3000.
- `gifted`: how many subs were gifted.
- `cheered`: how many bits.
- `raided`: how many viewers.
- `hype`: the level of the hype train, when it starts, moves or ends.
- `polled`: the poll's title, when it starts or gets votes.
- `poll_ended`: the winning choice.
- `followed`, `went_live`, `went_offline`: no value.

An event only arrives while a mapping or a running script uses it. The first
ones can take a second after a script starts. If your sign-in doesn't allow an
event, the Twitch page says which permission it needs.

## Details of an event

Fields hold the details of the latest event, such as who did it:

```
on @TWITCH.cheered >= 100 {
    run @TWITCH.chat("{@TWITCH.user_name} cheered {@TWITCH.bits} bits!")
}
```

- Every event: `event` (Twitch's name for its kind), `user_name`, `message`.
- Redemptions: `reward`, and `input` for what the viewer typed.
- Subs, cheers and raids: `tier`, `months`, `bits`, `viewers`.
- Hype trains: `hype_level`, `hype_progress`, `hype_goal`.
- Polls: `poll_title`, `poll_status`, `poll_winner`, `poll_votes`.

The next event overwrites them, even one of another kind. If your block has a
`wait` or a `launch`, save what you need first:

```
on @TWITCH.subscribed {
    set who to @TWITCH.user_name
    set months to @TWITCH.months
    wait 2s
    run @TWITCH.chat("Thanks {who}, {months} months in!")
}
```

Without the first line, `{who}` could be someone else after the wait.

## Chat commands

`is` compares the whole message, including upper and lower case. Here `!HUG`
and `!hug @someone` do nothing:

```
on @TWITCH.chatted is "!hug" {
    run @TWITCH.chat("{@TWITCH.user_name} gets a hug")
}
```

Some chat apps add invisible characters to the end of a message, so it can be
sent twice in a row. They are left out here, and every `!hug` counts.

Messages sent by this extension don't arrive as `chatted`, so a reply can't
trigger itself. Messages you type yourself do.

## Redemptions

```
on @TWITCH.redeemed is "Dance" {
    set who to @TWITCH.user_name
    set what to @TWITCH.input
    if what is not "" {
        run @TWITCH.chat("{who} redeemed Dance: {what}")
    }
}
```

## Using recipes

Pass the details to a recipe as arguments. It then keeps them for as long as it
runs:

```
recipe welcome(who, months) {
    if months >= 12 {
        run @TWITCH.announce("Welcome back, {who}!")
    }
    wait 2s
    run @TWITCH.chat("Say hi to {who}")
}

on @TWITCH.subscribed {
    set who to @TWITCH.user_name
    set months to @TWITCH.months
    launch welcome(who, months)
}
```

## Waiting for a second event

An `on` inside another one listens only while the outer block runs. This gives
a shoutout to anyone who cheers within a minute of a new sub:

```
on @TWITCH.subscribed {
    set who to @TWITCH.user_name
    run @TWITCH.chat("Welcome {who}! First cheer gets a shout.")
    on @TWITCH.cheered >= 500 {
        set fan to @TWITCH.user_name
        run @TWITCH.chat("{fan} cheered for {who}")
    }
    wait 60s
}
```

Another sub during that minute starts the block again, with the new name in
`who`.

## Acting on the channel

- `chat(message)`: sends a chat message, up to 500 characters.
- `announce(message)`: sends an announcement, up to 500
  characters.
- `clip(title)`: clips the last 30 seconds. The title is optional.
- `marker(description)`: adds a stream marker. The description is optional.
- `title(title)`: sets the stream title, up to 140 characters.
- `commercial(seconds)`: runs a commercial of 30 to 180 seconds, in steps of
  30. It is 60 if you leave it out.
- `poll(title, first, second, third, fourth, fifth, seconds)`: starts a poll
  with two to five choices. The title can have up to 60 characters, and a
  choice up to 25. It lasts 5 minutes unless you give 15 to 1800 seconds.

```
on @TWITCH.chatted is "!clip" {
    run @TWITCH.clip("{@TWITCH.user_name} asked")
}
run @TWITCH.marker("chapter two")
run @TWITCH.commercial(60)
run @TWITCH.poll("Shoes?", "Yes", "No")
```

To set the seconds of a poll with fewer choices, pass `""` for the others:

```
run @TWITCH.poll("Song?", "Fast", "Slow", "", "", "", 60)
```

## Errors

A method returns true once the request is sent, and false if it can't be, for
example when you aren't signed in. A text that is too long isn't sent, and the
call returns `none`.

Twitch can still refuse a request. The reason is in `error`, until something
succeeds:

```
on @TWITCH.error changes {
    if @TWITCH.error is not "" {
        set @status to "Twitch said no: {@TWITCH.error}"
    }
}
```

## Your channel

- `live`: whether the stream is live.
- `user`: the account that is signed in.
- `connected`: whether every event you use is being received.

```
on @TWITCH.went_live {
    run @TWITCH.title("Live now")
}
if @TWITCH.connected is true and @TWITCH.live is true {
    set @status to "Live as {@TWITCH.user}"
}
```
