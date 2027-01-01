# The Vale · v0.2.0-beta · Build 1e02fa-9c1bcbb2

**EN** · [RU](BUILDING.ru.md)

To play, [download the game](https://github.com/ryuhmanov-m/vale-rpg/releases/download/v0.2.0-beta/vale.mrpack) and follow the [installation guide](README.md#first-launch). The rest of this page is for building a local copy or replacing the Horizon mod API.

## Release contents

- The [player archive](https://github.com/ryuhmanov-m/vale-rpg/releases/download/v0.2.0-beta/vale.mrpack) contains the starting world, settings, shaders and nine modules. Save it as `vale.mrpack` next to `rebuild.py`.
- The [source at the release tag](https://github.com/ryuhmanov-m/vale-rpg/archive/refs/tags/v0.2.0-beta.zip) includes the six executable modules and four shared crates. When using Git, select `v0.2.0-beta`.
- The [Horizon API source](https://github.com/ryuhmanov-m/vale-rpg/releases/download/v0.2.0-beta/api-source.tar.xz) is the matching [upstream archive](https://github.com/horizon-rust/horizon/releases/download/sdk-a397caeaceaf33013856fcc42e439022effa5edb/api-source.tar.xz). It includes the generated code.

| Directory | Contents |
|---|---|
| [engine](source/engine) | Characters, quests, law and wildlife |
| [ui](source/ui) | Interface, trading and journal |
| [camera](source/camera) | Camera and dialogue framing |
| [moves](source/moves) | Combat, animation and movement |
| [drops](source/drops) | Dropped items |
| [mood/loader](source/mood/loader) | Resource packs and shaders |
| [crates](source/crates) | Shared data and game rules |

The pack is a ZIP file. The story module is in `overrides/horizon-mods/vale.hmod`, another ZIP. Dialogue in `data/vale/saga/scene` contains spoilers.

## Check the release

Run this from the extracted source directory with Python 3.11 or newer. On Windows you can use `py -3` instead of `python3`.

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

Download `api-source.tar.xz` from this release and check its hash below. Extract it into `local-api`, which should then contain `Cargo.toml`, `Cargo.lock` and `crates`. Edit the library before the last command.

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
| `vale.mrpack` | `ce66826856515ff8b4289d29b64198b01b112ebfeb501255ffba950fda5708d1` |
| `api-source.tar.xz` | `66d2429e1c0f868313935ea331c8106044316211a614193b220df1c4171b2832` |
