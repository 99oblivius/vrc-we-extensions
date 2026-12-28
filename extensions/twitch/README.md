# twitch

Reacts to what happens on your Twitch channel, and sends messages, polls, clips and more.

```
on @TWITCH.redeemed is "Dance" {
    run @TWITCH.chat("{@TWITCH.user_name} wants a dance!")
}
```

## Setup

1. Install the extension and open its page.
2. Press **Connect**, open the link, and approve the client on Twitch.

The client never asks for your password.

The page and the status bar show how it's going:

| Status | Meaning |
|---|---|
| Not signed in | Press Connect. If you were already signed in, your keyring may be locked. Unlock it and press Reconnect |
| Signed in | None of your mappings or scripts use Twitch yet |
| Connecting | It is connecting, or has lost the connection |
| Waiting | Twitch hasn't confirmed everything your mappings use. The page says what is missing |
| Connected | Ready |
| Sign-in expired | Connect again |

## Events

Each is a signal you can use in a trigger or in a script:

| Signal | Value |
|---|---|
| `chatted` | the message |
| `redeemed` | the reward's title |
| `subscribed` | the tier: 1000, 2000 or 3000 |
| `gifted` | how many subs |
| `cheered` | how many bits |
| `raided` | how many viewers |
| `hype` | the hype train's level |
| `polled`, `poll_ended` | the poll's title; the winning choice |
| `followed`, `went_live`, `went_offline` | none |

Fields hold the details of the latest event: `event`, `user_name`, `message`, `reward`, `input`, `bits`, `tier`, `months`, `viewers`, `hype_level`, `hype_progress`, `hype_goal`, `poll_title`, `poll_status`, `poll_winner` and `poll_votes`.

There are also `connected`, `live`, `user` (your account) and `error` (the latest problem).

## Actions

| Method | Notes | Twitch permission |
|---|---|---|
| `chat(message)` | up to 500 characters | `user:write:chat` |
| `announce(message)` | up to 500 characters | `moderator:manage:announcements` |
| `clip(title)` | the last 30 seconds. The title is optional | `clips:edit` |
| `marker(description)` | only while live. The description is optional | `channel:manage:broadcast` |
| `title(title)` | the stream's title, up to 140 characters | `channel:manage:broadcast` |
| `commercial(seconds)` | 30 to 180, in steps of 30. 60 if left out | `channel:edit:commercial` |
| `poll(title, first, second, …, seconds)` | 2 to 5 choices of up to 25 characters, and a title of up to 60. 15 to 1800 seconds, 5 minutes if left out | `channel:manage:polls` |

They return true once the request is sent. If Twitch refuses it, the reason is in `@TWITCH.error` and on the page.

You'll find examples for all of these in the [docs page](src/docs.md).

## Privacy

The extension runs on your computer, and I receive none of your data.

- Your sign-in is kept in your system's keyring. Your account's name, id and permissions are kept in the client's storage. **Forget the token** deletes all of it.
- What Twitch sends, such as messages and user names, only stays in memory. It isn't shared with your contacts.
- It connects only to `id.twitch.tv`, `api.twitch.tv` and `eventsub.wss.twitch.tv`, under [Twitch's privacy notice](https://www.twitch.tv/p/legal/privacy-notice/).

## Source

| File | Contents |
|---|---|
| `manifest.rs` | the manifest |
| `lib.rs` | one task per job: signing in, renewing the token, listening, subscribing, sending |
| `protocol.rs` | Twitch's URLs, requests and messages |
| `page.rs` | the page and the status line |

```bash
cargo wasm -p twitch
cargo test -p twitch
```

If you fork it, [register your own application](https://dev.twitch.tv/console/apps) as a public client and replace `CLIENT_ID` in `lib.rs`. Twitch doesn't allow two applications to share one ID.

### How the sign-in works

It uses Twitch's [device code flow](https://dev.twitch.tv/docs/authentication/getting-tokens-oauth/#device-code-grant-flow), which doesn't need a client secret or a redirect:

1. The extension asks Twitch for a code, and shows Twitch's link with the code in it.
2. It asks Twitch every few seconds whether you have approved.
3. It stores the access token and the refresh token in the keyring.
4. It renews the token a minute before it expires, or when Twitch answers a request with 401. That request is then sent once more.

A refresh token works once, and expires after 30 days without use. After that you have to connect again.
