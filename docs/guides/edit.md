# Change a scene

A change is a list of commands. All of them happen, or none does.

| Command | Keys |
|---|---|
| `spawn` | `components`: `{"Lamp": {"watts": 40}}`; fields left out have their defaults |
| `despawn` | `id` |
| `set` | `id`, `field` (`Component.field`), `value`, and `expect` to refuse if it has changed |
| `add` | `id`, `component`, `values` |
| `remove` | `id`, `component` |
| `reparent` | `id`, `parent` (or `null`) |
| `call` | `name`, `args`: an action of the game, such as `grid` |

Look before you change: `--dry-run` reports every error and every change.

```console
$ valk patch --scene town.valk --dry-run --commands '{"op":"set","id":"00000000000000a1","field":"Lamp.watts","value":80}'
```

`--write` saves the result to the scene file. Without it the file is not touched.

```console
$ valk patch --scene town.valk --write --commands '[{"op":"set","id":"00000000000000a1","field":"Lamp.watts","value":80}]'
$ valk patch --scene town.valk --write --commands '{"op":"call","name":"grid","args":{"x":2,"z":2,"spacing":3}}'
```

A wrong name says what was meant, and nothing changes:

```console
$ valk patch --scene town.valk --commands '{"op":"set","id":"00000000000000a1","field":"Lamp.wats","value":1}'  # exit 2
```

## Writing a scene by hand

A `.valk` file is `valk 1`, then one block per entity. Each line in a block is indented two spaces.
Commands are safer than editing the text: they check as they go.

```valk
valk 1

entity 00000000000000d1

  Name.name = "cart"
  Transform.position = [1.0, 0.0, 2.0]
  Lamp.watts = 40.0

entity 00000000000000d2

  Name.name = "cargo"
  Parent.entity = @00000000000000d1
  Transform.position = [0.0, 1.0, 0.0]
```

Text goes in quotes, lists in `[ ]`, and an entity ID that is a value is written with `@`. A child's
position is relative to its parent.

## In a running session

`undo` and `redo` take one change at a time. They leave another caller's change alone unless you
pass `force: true`.

`restore` with a `tick` that has run goes back to it, with the commands given at that tick applied,
and forgets what came after; `save_journal` first if you may want it. It is also the way on after a
system has panicked. It too needs `force: true` to forget another caller's change.

For several changes you want to see before anyone else does, use `begin`, then `edit` and `query`
with the `transaction` number, then `commit` or `rollback`. A commit is refused when something it
would write has changed since `begin`. To also guard what you only read, give a `set` an `expect`.

## Merging two people's work

`valk merge --install` prints the git settings for a merge driver that merges `.valk` files field
by field. Two sides that change the same field conflict; anything else merges.
