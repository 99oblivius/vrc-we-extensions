# vrc-we-extensions

Extensions for [vrc-WiredExpressions](https://github.com/99oblivius), a desktop app that controls your VRChat avatar, and lets friends you trust control it as well.

You'll find the extensions I maintain here, and the SDK to make your own.

| Extension | What it does |
|---|---|
| [`camera`](extensions/camera) | Moves VRChat's camera, plays camera tracks and changes its settings |
| [`intiface`](extensions/intiface) | Vibrates devices connected to Intiface Central |
| [`twitch`](extensions/twitch) | Reacts to chat, redemptions, subs and more. Sends messages, polls and clips |

To install them, open **Settings → Extensions** in the client and add this repository. The address is already filled in for you:

```text
https://github.com/99oblivius/vrc-we-extensions/releases/latest/download/index.json
```

## Make your own

If you know a bit of Rust, you can give the client new script functions, pages and windows, or connect it to other programs and devices.

```rust
async fn start(cx: Cx<Self>) {
    cx.sleep(Duration::from_secs(60)).await;
    cx.signal("minute", 1.0);
}
```

1. [Install Rust, then fork and clone this repository](sdk/GUIDE.md#set-up).
2. Copy the template and set its name in `extensions/my_extension/Cargo.toml`:

   ```bash
   cp -r template extensions/my_extension
   ```

3. Build it:

   ```bash
   cargo wasm -p my_extension
   ```

4. In the client, open **Settings → Extensions → Install from file** and pick `target/wasm32-unknown-unknown/release/my_extension.wasm`. After your next build you only need to press the reload button in its row.

From there:

- [The guide](sdk/GUIDE.md) explains OSC, tasks, connections, devices, logs and tests.
- [The examples](sdk/examples) are small files you can copy from, one for each feature.
- [The SDK's README](sdk/README.md) lists the manifest, the limits and the page widgets.

## Safety

Extensions run in a sandbox. They can't touch your files, network or other programs without asking the client. The client only allows what the extension declared, and you get to read that before you install it.

If an extension crashes, only that extension restarts. After three crashes in a minute it gets switched off.

[POLICY.md](POLICY.md) says what can be listed here. If you find a vulnerability, please report it privately ([SECURITY.md](SECURITY.md)).

## Contributing

Contributions, issues and SDK requests are all welcome! [CONTRIBUTING.md](CONTRIBUTING.md) has the details.

## License

- The SDK is under [Apache 2.0](sdk/LICENSE).
- The template and the extensions are under MIT ([extensions](LICENSE), [template](template/LICENSE)).
- Releases include every third-party license in `THIRD-PARTY-NOTICES.txt`.

## Contact

oblivius (Livi)

- Discord: https://discord.gg/B9DRpBMd6U
- Email: projects@oblivius.dev

## AI transparency

vrc-WiredExpressions was created by a solo developer, who made every design, protocol, security, and graphical decision. Its code and icons were created in collaboration with AI tools, and are reviewed, tested, and maintained by the developer. Its localizations were co-written with AI assistance and peer-reviewed by speakers of each language.

The app does not generate AI content. Its voice triggers use machine-learning models that run locally on your device: audio and speech models analyze your microphone audio, and pronunciation models help work out how the phrases you type sound.
