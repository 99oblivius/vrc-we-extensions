# template

A small extension to copy. It counts (that's really all it does). Scripts can call `@TEMPLATE.add(5)` and read `@TEMPLATE.count`, and its page has a button to reset the count.

## Start from it

1. Copy it: `cp -r template extensions/my_extension`
2. Set `name`, `authors` and `description` in `extensions/my_extension/Cargo.toml`.
3. Rename the namespace `TEMPLATE` and the page's title in `src/lib.rs`.
4. Write your page for the script docs in `src/docs.md`.

Then build and test it:

```bash
cargo wasm -p my_extension
cargo test -p my_extension
```

In the client, install `target/wasm32-unknown-unknown/release/my_extension.wasm`. After your next build, press the reload button in its row.

## What to look at

| In `src/lib.rs` | You'll see how to |
|---|---|
| `manifest` | declare fields, a method, a signal, an action, a condition and a page |
| `start` | load a stored value |
| `event` | answer a script, accept a value it sets, and react to a button and a switch |
| `publish` | update the fields and the page |
| `tests` | test it without the client |

The [guide](../sdk/GUIDE.md) covers the rest, like connections and devices.

## Terms

If users need to accept terms before installing your extension, add them to the manifest:

```rust
terms: Some(Terms {
    label: "My extension terms".into(),
    url: "https://example.org/terms".into(),
    ..Terms::default()
}),
```

You can also link to the terms of the service you use, or write a short text in `inline` and leave out `url`.

The client never downloads the link, so it can't tell when that page changes. To ask everyone again, put the new text's SHA-256 in `sha256` and release a new version.
