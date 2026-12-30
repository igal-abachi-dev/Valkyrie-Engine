# Working on Valkyrie Engine

A game engine for Windows 11 in Rust, DirectX 12 and PhysX 5. AI agents use it to build games and to prove that they work. You are helping to build the engine itself.

## Where things are

| Read | For |
|---|---|
| `backlog.md` | What to do next: tasks, dependencies, status, "Done when" |
| `PLAN.md` | What we build and why. Sections 1 to 4 first, then your milestone in section 11 |
| `spikes.md` | What we measured. Its numbers beat opinions |
| `oss-insights.md` | How other engines solve things, in our own words |
| `idea.md` | The original vision. Where it differs, `PLAN.md` wins |
| `crates/` | The engine |
| `xtask/` | The commands below |
| `native/` | Our C and C++ around PhysX |
| `docs/` | Guides and the crate template |
| `spikes/` | Prototypes. Read them for ideas and numbers; do not change or copy them blindly |

## Commands

```
cargo xtask setup              fetch and build PhysX, once
cargo xtask doctor             check compilers, Windows SDK and graphics driver
cargo xtask check              format, lints, tests, licences, unsafe code, interfaces, backlog
cargo xtask interface --accept accept a changed public interface, after the person said yes
cargo xtask bench [NAME]       measure speed, on an idle PC (--accept makes it the reference)
cargo test -p NAME             one crate
```

- The compiler is pinned in `rust-toolchain.toml`. Clang 23.1.7 must be installed; `doctor` says where it looks.
- Downloads and built libraries go to `%LOCALAPPDATA%\valkyrie` (`VALKYRIE_CACHE` overrides). `VALKYRIE_PHYSX_DIR` points `setup` at a PhysX checkout you already have.
- `check` builds into `target/check`, so it can run while `xtask` itself is running.

## How to work

1. Start engine work only when the person has said to. Take a task from `backlog.md` whose dependencies are all Done.
2. One agent, one crate, one copy of the repository. A change to another crate's public interface is a separate request.
3. Public types and tests come first. Tasks marked "Review: You" wait for the person's yes.
4. Write the test that fails, then the code. Update `backlog.md` in the same change.
5. If the work shows that the plan is wrong, say so and change the plan first.

## Git belongs to the person

The person reviews every change and does all git work by hand, in Sourcetree.

- **Never run a git command that changes anything:** no `init`, `add`, `commit`, `push`, `pull`, `fetch`, `merge`, `rebase`, `checkout`, `switch`, `restore`, `reset`, `stash`, `branch`, `tag`, `worktree` or `config`. The same goes for `gh` and anything else that changes the remote repository.
- Reading is fine: `status`, `diff`, `log`, `show`, `blame`.
- Only change files in the folder you were given, and leave the changes there for review.
- To undo your own edit, edit the file back. Never use git for it: the person may have changes there too.
- Finish with a list of the files you changed and why, and a suggested commit message.

## Rules for all code

- **The World owns the game state.** PhysX, the graphics card and Wasm hold copies that can be thrown away and rebuilt.
- **Changes from outside go through commands,** whoever sends them: agent, command line, network or replay.
- **Components are plain data** of fixed size. Text, lists and handles live in side stores.
- **Fail loudly.** An error has a code, a message, the entity, the file and line, and a suggested fix.
- **One way to do each thing.** Extend what exists before adding a second way.
- **Work on whole columns,** not one entity at a time, above all across the Wasm boundary.
- `render` and `physics` never depend on each other. `game` uses only `core` and must compile for Wasm.
- Unsafe code only in `ecs`, `physics`, `gpu`, `script`, `asset`, `save` and `engine`, with a comment that says why it is sound.
- Public items have a purpose, units, ranges and an example that runs.

## Same start, same commands, same result

This is the engine's main promise. In anything that changes the World:

- No clock, no thread or memory address, no random numbers except the named streams.
- Never walk a `HashMap` or `HashSet`: the order changes with every run. Use a sorted or indexed structure.
- Gather parallel results in a fixed order. Add up floating point numbers in a fixed order.
- Create entities and bodies in `StableId` order, and break ties by `StableId`. Row order depends on history.
- C++ is built with `-ffp-contract=off` and never with fast-math.
- Things only for show, such as particles, stay out of the World's hash.

## Settled, with measurements behind it

Do not reopen these without a new measurement: DirectX 12 only, HLSL, PhysX on the processor (TGS, 8 and 1 iterations), our own entity system, visibility buffer with hybrid lighting, game code in Wasm, `.valk` as the only scene format, 64-bit world positions with 32-bit physics and rendering.

## Reference sources in `OSS/`

- **Never copy, adapt or translate anything from Unreal or Unity,** in any language. Nothing from `OSS/` goes into another folder.
- Do not have their files open in the session that writes our code. Get a description in plain words first, then design our own.
- Bevy, Godot and O3DE may be reused with their notices. Record it in `THIRD-PARTY.md`.

## Measuring and reporting

- A speed claim needs five runs, one at a time, on an idle PC: typical and slowest 1%, with units and settings.
- Say what you ran and what happened. "Not tested" is a good answer; a guess written as a fact is not.
- Run without a window. Leave viewers to the person.
- Files that tools produce go outside the repository.

## Ask first

Adding a dependency. Changing a public interface, an accepted picture or an accepted speed result. Starting other agents for a test, because it uses the person's token budget. Deleting anything you did not make.
