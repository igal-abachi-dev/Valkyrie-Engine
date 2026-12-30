# Run it and check that it works

```console
$ valk run --scene town.valk --seconds 2
```

Running alone proves little. State what must always be true, and let the engine watch every tick.

| `check` | Keys | Breaks when |
|---|---|---|
| `field` | `field`, `compare`, `value`, `with` | an entity with the field fails the comparison |
| `finite` | | a number is infinite or NaN |
| `inside_world` | `limit` (m) | a position is farther out on any axis |
| `parents_exist` | | a parent is missing |
| `speed` | `max` (m/s) | something the simulation moved went faster |

`allow_ticks` lets a rule fail for that many ticks in a row. `valk check` exits 1 when one breaks:

```console
$ valk check --scene town.valk --ticks 60 --rules '[{"name":"sane","check":"finite"},{"name":"inside","check":"inside_world","limit":1000}]'
$ valk check --scene town.valk --ticks 600 --rules '[{"name":"car stops at the gate","check":"field","field":"Transform.position[0]","compare":"<","value":8.5,"with":["Velocity"]}]'  # exit 1
```

The answer names the rule, the tick, the entity and the value found, and a `checkpoint` tick.

In MCP or a served session: `rule_add`, then `step`. `run_until` runs until something matches.
