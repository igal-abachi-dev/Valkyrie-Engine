# Working with a Valkyrie world

A world is a set of entities. Each entity has an ID (16 hex digits) and components: plain data with
named fields. Time passes in ticks, 60 a second. You change the world with commands, never by hand
at run time, and every change can be undone.

| Job | Guide |
|---|---|
| Find out what is there | [inspect.md](inspect.md) |
| Change a scene | [edit.md](edit.md) |
| Run it and check that it works | [run-and-check.md](run-and-check.md) |
| Find a bug | [find-a-bug.md](find-a-bug.md) |
| Write game code | [write-a-game.md](write-a-game.md) |

Reference: [components](../reference/components.md), [tools](../reference/tools.md),
[error codes](../reference/errors.md),
[vehicles](../reference/vehicles.md) (making and driving them, with measured figures).

## Two ways in

- **Command line:** `valk <command> --scene FILE`. Each call starts from the file. To keep a world
  running between calls, start `valk serve --name NAME --scene FILE` and give `--connect NAME`.
- **MCP:** `valk mcp --scene FILE` (or `--connect NAME`). One session for as long as you are
  connected. Tools not listed are found with `tools` and run with `call`.

Exit codes: 0 done, 1 a check failed, 2 the command could not be carried out. Add `--json` for
output a program can read.

The examples in these guides are run by the tests, in a folder that holds `town.valk`.
