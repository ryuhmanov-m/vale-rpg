# Third-party components of The Vale

The Vale uses the **Horizon mod API**. The API and its use are covered by the
[GNU Lesser General Public License, version 3 or later](LICENSES/LGPL-3.0.txt).
The [GNU GPL version 3](LICENSES/GPL-3.0.txt) is included. Earlier MIT-licensed
Horizon work retains its [MIT notice](LICENSES/Horizon-MIT.txt).

Horizon is a separate project by Ludovic Marie and the Horizon contributors.
The author's [licence](LICENSE) applies to the original work in The Vale.
It does not replace the licences of third-party components.

## Source and relinking for v0.2.0-beta

- [Player archive, source and instructions](https://github.com/ryuhmanov-m/vale-rpg/releases/tag/v0.2.0-beta)
- [Application code, manifests, lockfiles and build tools](https://github.com/ryuhmanov-m/vale-rpg/archive/refs/tags/v0.2.0-beta.zip)
- [Instructions for rebuilding with a modified API](https://github.com/ryuhmanov-m/vale-rpg/blob/v0.2.0-beta/BUILDING.md)
- [Horizon API source with generated files](https://github.com/ryuhmanov-m/vale-rpg/releases/download/v0.2.0-beta/api-source.tar.xz) and [the same archive from Horizon](https://github.com/horizon-rust/horizon/releases/download/sdk-a397caeaceaf33013856fcc42e439022effa5edb/api-source.tar.xz)
- API archive SHA-256 `66d2429e1c0f868313935ea331c8106044316211a614193b220df1c4171b2832`

The six WebAssembly modules use the unmodified library sources from
[Horizon a397cae](https://github.com/horizon-rust/horizon/tree/a397caeaceaf33013856fcc42e439022effa5edb).
The archive includes horizon-mod-api, horizon-mod-api-macros,
horizon-mod-vocab, horizon-mod-runtime, horizon-core and horizon-simd.
You may modify, relink and debug the LGPL-covered parts. The release includes
all six application modules and four local saga libraries in source form.
The original player archive supplies the world and the three data-only
modules. Rebuilding does not require the author's private repository.

[SDK release and signed metadata](https://github.com/horizon-rust/horizon/releases/tag/sdk-a397caeaceaf33013856fcc42e439022effa5edb)
· [Horizon notices](https://github.com/horizon-rust/horizon/blob/a397caeaceaf33013856fcc42e439022effa5edb/THIRD_PARTY_NOTICES.md)
· [fdlibm](LICENSES/fdlibm.txt)

## Rust dependencies

[Crate notices](LICENSES/Crates.txt) list the dependencies of the modules and
SDK, including platform-specific, development and build-time dependencies.
Rust 1.99.1 also provides [its library notices](https://github.com/rust-lang/rust/tree/1.99.1).
A [Rust MIT notice](LICENSES/Rust-MIT.txt) is included.

## Minecraft

Players need their own copy of Minecraft Java Edition and a compatible
Horizon installation. Neither is bundled. Minecraft is a trademark of
Mojang Synergies AB. The Vale is an independent creation by ryuhmanov-m.

**Not an official Minecraft product. Not approved by or associated with
Mojang or Microsoft.**
