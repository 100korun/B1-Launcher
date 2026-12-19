# B1 Launcher

A lightweight Minecraft launcher for me and my friends — no ads, no telemetry.

![Installed mods of an instance](docs/screenshot-mods.png)

<details>
<summary>Mod catalog</summary>

![Mod catalog powered by Modrinth](docs/screenshot-browse.png)

</details>

## Features

- **Instances** for vanilla, **Fabric**, **Quilt**, **Forge** and **NeoForge**, each with its own game folder,
  memory, JVM arguments and Java override; change the version of an instance at any time
- **Offline accounts** (nickname only; Microsoft login is planned)
- **Automatic Java**: the right Eclipse Temurin runtime is downloaded from Adoptium
- **Mod catalog** powered by [Modrinth]: search, sort, install with required dependencies
- **Installed mods**: enable/disable, remove, check and apply updates
- **Modpacks**: import and export `.mrpack`
- English and Russian interface; custom window background
- Game logs in the launcher, stop button, optional minimizing while playing
- **Self-update** from GitHub Releases

Supported platforms: Windows and Linux (x86_64), macOS on Apple Silicon (M1 and newer).

## Download

Grab the latest build from [Releases](https://github.com/100korun/B1-Launcher/releases):
`b1-launcher-x86_64-pc-windows-msvc.zip` for Windows or
`b1-launcher-x86_64-unknown-linux-gnu.tar.gz` for Linux,
`b1-launcher-aarch64-apple-darwin.zip` for macOS. Unpack and run — no installer needed.

**Windows:** the exe is not code-signed, so SmartScreen may warn "Windows protected your PC".
Click **More info → Run anyway** (or, before unpacking: zip → Properties → **Unblock**).

**macOS (Apple Silicon only):** move `B1 Launcher.app` to Applications. The app is not
notarized, so the first start is blocked: right-click the app → **Open** → **Open**, or run
`xattr -cr "/Applications/B1 Launcher.app"` in Terminal. Minecraft 1.19 and newer run on
Apple Silicon; older versions are not supported on Mac yet.

## Where data is stored

| OS      | Folder                           |
|---------|----------------------------------|
| Windows | `%APPDATA%\B1 Launcher`          |
| Linux   | `~/.local/share/b1launcher`      |
| macOS   | `~/Library/Application Support/B1-Launcher` |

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
3. The `Release` workflow builds Windows, Linux and macOS binaries and publishes them; running
   launchers will offer the update.

## Tech stack

Rust, [egui](https://github.com/emilk/egui) / eframe (glow backend), tokio, reqwest.

## License

[MIT](LICENSE)

[Modrinth]: https://modrinth.com
