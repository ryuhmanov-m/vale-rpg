# The Vale · 0.3.0 beta · Build 0ce9cf-e4876dee

**EN** · [RU](BUILDING.ru.md)

To play, choose one of the two [player downloads](README.md#first-launch). This guide explains how to check the release files, build a copy or replace the Horizon mod API.

[English download](https://github.com/ryuhmanov-m/vale-rpg/releases/download/v0.3.0-beta/vale.mrpack) · [Game source](https://github.com/ryuhmanov-m/vale-rpg/releases/download/v0.3.0-beta/vale-source.zip) · [Library source](https://github.com/ryuhmanov-m/vale-rpg/releases/download/v0.3.0-beta/api-source.tar.xz) · [Checksums](https://github.com/ryuhmanov-m/vale-rpg/releases/download/v0.3.0-beta/SHA256SUMS.txt)

## Release contents

- Each player archive contains the starting world, settings, shaders and nine modules. Choose `vale.mrpack` to start in English or `vale-ru.mrpack` to start in Russian. Place it next to `rebuild.py`.
- The application source in `vale-source.zip` includes six executable modules and four shared crates. The English build uses the installation labels and artwork in [localized/en_us](localized/en_us). Both versions contain the same game rules and both languages.
- The matching [Horizon API source](https://github.com/horizon-rust/horizon/releases/download/sdk-a397caeaceaf33013856fcc42e439022effa5edb/api-source.tar.xz) comes in `api-source.tar.xz`.

| Directory | Contents |
|---|---|
| [engine](source/engine) | Characters, quests, law and wildlife |
| [ui](source/ui) | Interface, trading and journal |
| [camera](source/camera) | Camera and dialogue framing |
| [moves](source/moves) | Combat, animation and movement |
| [drops](source/drops) | Dropped items |
| [mood/loader](source/mood/loader) | Resource packs and shaders |
| [crates](source/crates) | Shared data and game rules |

The pack is a ZIP file. The story module is in `overrides/horizon-mods/vale.hmod`, another ZIP. Dialogue in `data/vale/saga/scene` and its translations in `data/vale/saga/i18n/en_us` contain spoilers.

## Check the release

If you chose the Russian download, substitute `vale-ru.mrpack` for `vale.mrpack` throughout. Run this from the extracted source directory with Python 3.11 or newer. On Windows you can use `py -3` instead of `python3`.

```sh
python3 rebuild.py vale.mrpack --check
```

The check runs offline. Before making changes, it verifies the archive, source files, executable hashes, embedded animations and licence notices against [release.json](release.json). Preserve the original line endings.

## Build a local copy

Use Python 3.11+, Git, [rustup](https://rustup.rs/) and the build tools required by Rust on your platform. These commands were tested on macOS with Python 3.15. If you already have the matching toolchain and mod builder, skip their installation.

```sh
rustup toolchain install 1.99.1 --component rust-src --target wasm32-unknown-unknown
cargo +1.99.1 install --locked --git https://github.com/horizon-rust/horizon --rev a397caeaceaf33013856fcc42e439022effa5edb cargo-horizon-mod
python3 rebuild.py vale.mrpack --output vale-local.mrpack
```

The builder works in a temporary directory. It may need network access for SDK metadata and dependencies. Use a fresh output name. The default is one build at a time. Pass `--jobs 2` to run two builds concurrently.

## Replace the Horizon mod API

The API and its use are covered by the [GNU LGPL v3 or later](LICENSES/LGPL-3.0.txt). You can modify the library, relink the game and run the resulting work.

Take `api-source.tar.xz` from this release and check its hash below. Extract it into `local-api`, which should then contain `Cargo.toml`, `Cargo.lock` and `crates`. Edit the library before the last command.

```sh
mkdir local-api
tar -xJf api-source.tar.xz -C local-api
# Edit local-api/crates before running the next command.
python3 rebuild.py vale.mrpack --api local-api --output vale-modified.mrpack
```

All six modules use the supplied library. Horizon still needs its own SDK metadata and dependency pins. Import the resulting pack as a separate instance and select `nightly-2026-12-28-a397cae`. The library must remain compatible with the game.

A fresh build can differ byte-for-byte from the published binaries. For the official release, use the original archive and the corresponding SHA-256 digest.

## Reference files

| File | SHA-256 |
|---|---|
| `vale.mrpack` | `092f6476e934e07f06f169b5851ad8c9e9711cff7cf9bbf77a5e574834c4cd3e` |
| `vale-ru.mrpack` | `3a777d2eb80db651000dcca534e66bd820105f57a1a0af21c75a671c355bf917` |
| `api-source.tar.xz` | `66d2429e1c0f868313935ea331c8106044316211a614193b220df1c4171b2832` |
