# Third-party work

What this repository uses from others, and on what terms. Rust crates from crates.io are listed
in `Cargo.lock`; `cargo xtask check` refuses a licence that is not on its allow-list.

| Work | Licence | What we took | Where |
|---|---|---|---|
| [PhysX 5.9.1](https://github.com/NVIDIA-Omniverse/PhysX), NVIDIA | BSD 3-Clause | The library itself, built from source. It is downloaded by `cargo xtask setup` and is not stored here. | `xtask/src/physx.rs`, `native/physx/` |
| [Jolt Physics](https://github.com/jrouwe/JoltPhysics), Jorrit Rouwe | MIT, text in [`LICENSE-JOLT`](spikes/14-vehicle-module/LICENSE-JOLT) | The vehicle model of Jolt 5.7.0, followed in our own Rust code. Keep the licence file with the module when it moves to `crates/`. | `spikes/14-vehicle-module/` |
| [OpenStreetMap](https://www.openstreetmap.org/copyright) contributors | ODbL | Map data of Tel Aviv, used to build the city. Credit OpenStreetMap wherever the city is shown. | `spikes/09-combined/` |
| [Poly Haven](https://polyhaven.com) | CC0 | Textures and models. Downloaded by script and not stored here. | `spikes/09-combined/fetch_assets.py` |
| [Helix-Save](https://github.com/igal-abachi-dev/Helix-Save), Igal Abachi | Same owner as this project | The save design, ported to Rust and changed. | `crates/valkyrie-save/` |

Unreal Engine and Unity sources are read for ideas only. Nothing from them is copied, adapted or
translated into this repository. See `AGENTS.md`.

## glam (MIT or Apache-2.0)

`crates/valkyrie-core/src/math` is our own code and `glam` is not a dependency. It follows
`glam`'s names and conventions, and a few formulas are the same as there (the matrix to
quaternion method and the orthonormal basis, which are published methods).
<https://github.com/bitshifter/glam-rs>
