# Contributing

Pull requests are welcome! If it's more than a fix, please open an issue first so we can agree on it before you spend time writing it.

## Contribution license

The SDK in this repository is offered under the [Apache License 2.0](sdk/LICENSE). The template and the extensions are offered under the [MIT License](LICENSE).

By submitting a contribution (a pull request, patch, or any other material) to this repository, you confirm that you wrote it, or otherwise have the right to submit it under the terms of the license of the part you changed, and that you keep the copyright in your contribution.

## Checks

Every pull request must pass these:

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

If you changed a dependency, update the notices in the same commit:

```bash
cargo about generate --locked --fail about.hbs --workspace -o THIRD-PARTY-NOTICES.txt
```

Please don't commit built modules.

## Adding an extension

Put it in `extensions/`, and add this to its `Cargo.toml` to have it released:

```toml
[package.metadata.vrc-we]
index = true
repository = "99oblivius/vrc-we-extensions"
disclosures = ["account"]
```

`repository` keeps it out of the releases of forks.

Use `disclosures` for anything users should know before installing that the manifest doesn't already show. The client has its own text for `account` (needs an account with a service) and `device_control` (controls physical devices). Anything else is shown the way you wrote it.

The name, version and author in the manifest must match `Cargo.toml`. `from_cargo!` does that for you, and the template already uses it.

Have a look at [POLICY.md](POLICY.md) to see what can be listed.

## Improving the SDK

Is there something an extension can't do yet? [Open an issue](https://github.com/99oblivius/vrc-we-extensions/issues) or ask on [Discord](https://discord.gg/B9DRpBMd6U), and tell me what you need it for.

Changes to the SDK need to work with older clients and older extensions:

- Raise `BOUNDARY_VERSION` for a new event, command, enum variant or manifest field.
- Add `#[serde(default)]` to any other new field.

## Releases

All extensions share one version. Pushing a `v<version>` tag builds the listed ones and publishes them in a release, along with an `index.json`. The client uses the index to check the size and SHA-256 of what it downloads.

You can build the same files into `dist/` yourself:

```bash
cargo modules
```

## Commit messages

`Area: what changed (why)`, several items joined with ` + `.
