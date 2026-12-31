# {name}

A Valkyrie game. The code is in `src/lib.rs` and builds for Wasm; the engine runs it.

| File | What it is |
|---|---|
| `src/lib.rs` | Components, systems, and the `game!` list that names them |
| `main.valk` | The scene the game starts from |
| `input.json` | Named controls. Code reads them with `Actions` |
| `tuning.json` | Numbers with a range and a unit. Code reads them with `Tuning` |
| `test.json` | Tool calls and the answers they must give |

## Commands

```
valk script test.json --game .            run the test
valk dev --game . --name {name}           serve a session that reloads when a file changes
valk summary --connect {name}             look at the served session
valk tool edit '{"commands":[{"op":"input","action":"accelerate","value":1}]}' --connect {name}
valk step --ticks 60 --connect {name}
valk tool api --connect {name}            every component, tool and action
```

`valk mcp --game .` offers the same tools over MCP.

## Rules of game code

- All state is in components. A system keeps nothing between calls.
- No clock and no chance except `Time` and `Random`.
- One system, one call a tick, over whole columns.
- A build error or a failing system leaves the World as it was, and says the file and line.
- `reload` takes new code, `input.json` and `tuning.json`. `main.valk` is read when a session starts.
