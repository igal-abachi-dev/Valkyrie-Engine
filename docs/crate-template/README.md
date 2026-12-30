# Crate template

To start a crate that `PLAN.md` section 5 lists, when its milestone starts:

1. Copy `src/` and `tests/` to `crates/<name>/`, and `Cargo.toml.template` to `crates/<name>/Cargo.toml`.
2. Replace `valkyrie-example` and `valkyrie_example` with the crate's name.
3. Write the public types and tests first (`AGENTS.md`, "How to work").
4. Run `cargo xtask interface --accept`, then `cargo xtask check`.

`cargo xtask check` builds this template, so it stays correct.
