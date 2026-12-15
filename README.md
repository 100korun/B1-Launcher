# B1 Launcher

A lightweight Minecraft launcher for me and my friends — no ads, no telemetry.

> Work in progress.

## Features (planned)

- Vanilla, Fabric and Quilt instances
- Offline accounts (Microsoft login later)
- Mod browser powered by [Modrinth](https://modrinth.com) with automatic dependency installation
- Mod update checks, enable/disable, removal
- `.mrpack` import and export
- Automatic Java download (Adoptium)
- Self-update via GitHub Releases

Supported platforms: Windows, Linux.

## Building

Requires a recent stable Rust toolchain.

```sh
cargo build --release
```

The binary will be in `target/release/`.

## Development

```sh
cargo fmt
cargo clippy -- -D warnings
cargo test
```

## Tech stack

Rust, [egui](https://github.com/emilk/egui) / eframe (glow backend), tokio, reqwest.

## License

[MIT](LICENSE)
