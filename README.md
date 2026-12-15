# B1 Launcher

A lightweight Minecraft launcher for me and my friends — no ads, no telemetry.

## Features

- **Instances** for vanilla, **Fabric** and **Quilt**, each with its own game folder,
  memory, JVM arguments and Java override; change the version of an instance at any time
- **Offline accounts** (nickname only; Microsoft login is planned)
- **Automatic Java**: the right Eclipse Temurin runtime is downloaded from Adoptium
- **Mod catalog** powered by [Modrinth]: search, sort, install with required dependencies
- **Installed mods**: enable/disable, remove, check and apply updates
- **Modpacks**: import and export `.mrpack` (Fabric/Quilt/vanilla packs; Forge/NeoForge are not supported yet)
- Game logs in the launcher, stop button, optional minimizing while playing
- **Self-update** from GitHub Releases

Supported platforms: Windows and Linux (x86_64).

## Download

Grab the latest build from [Releases](https://github.com/100korun/B1-Launcher/releases):
`b1-launcher-x86_64-pc-windows-msvc.zip` for Windows or
`b1-launcher-x86_64-unknown-linux-gnu.tar.gz` for Linux. Unpack and run — no installer needed.

## Where data is stored

| OS      | Folder                           |
|---------|----------------------------------|
| Windows | `%APPDATA%\B1 Launcher`          |
| Linux   | `~/.local/share/b1launcher`      |

Set the `B1_LAUNCHER_HOME` environment variable to use another folder (e.g. a portable setup).

Inside: `launcher.json` (settings, instances, accounts), `minecraft/` (shared versions,
libraries, assets), `instances/<id>/` (game folders), `java/<major>/` (downloaded runtimes).

## Building

Requires a recent stable Rust toolchain.

```sh
cargo build --release
```

On Linux you may need: `libxkbcommon-dev libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev libgl1-mesa-dev libwayland-dev`.

## Development

```sh
cargo fmt
cargo clippy --all-targets -- -D warnings
cargo test
```

Tests run offline on saved API responses in `tests/fixtures`. A few end-to-end tests that
download and start the game are ignored by default:

```sh
B1_TEST_DATA=/tmp/b1 B1_TEST_VERSION=1.21.4 B1_TEST_LOADER=fabric cargo test smoke -- --ignored --nocapture
```

## Releasing

1. Bump `version` in `Cargo.toml` and commit.
2. Tag and push: `git tag v0.2.0 && git push origin v0.2.0`.
3. The `Release` workflow builds Windows and Linux binaries and publishes them; running
   launchers will offer the update.

## Tech stack

Rust, [egui](https://github.com/emilk/egui) / eframe (glow backend), tokio, reqwest.

## License

[MIT](LICENSE)

[Modrinth]: https://modrinth.com
