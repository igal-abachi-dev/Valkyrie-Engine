# The command and tool interface (M2-01)

Status: **for your review.** It is built, so a change you ask for means rework.

## Types

| Type | In code | What it is |
|---|---|---|
| Command | `valkyrie_control::Command` | spawn, despawn, set, add, remove, reparent, call. Holds no identity. |
| Permission | `Caller`, `Rights` | read, write, execute, given by the server to the connection |
| Request number | `u64` | counts requests in a session |
| Result | `Outcome`, `Answer` | what changed, or every error with code and fix |
| Transaction | `Session::begin/stage/commit` | a private copy; commit is refused when something it saw changed |
| Journal | `Journal` | start state, seed, engine version, every change with its tick, a hash per tick |
| Tool | `ToolInfo` | name, purpose, input schema, right; one list for the command line and MCP |

## Choices you may want to change

1. **A call to a game action turns into plain commands.** Undo, replay and transactions then need
   no knowledge of actions.
2. **Stale writes are caught by value, not by a revision number.** `set` can carry `expect`, and a
   commit compares what the transaction saw with what is there now. A value that changed and
   changed back is therefore accepted. `backlog.md` said "revision per field".
3. **A paused session applies a request at once**, which is the same moment as the start of the
   next tick. `Session::queue` is for a session that runs on its own.
4. **Every client of the pipe is one caller, `local`.** The pipe admits only this Windows user, so
   there is nothing to tell them apart by.
5. **Undo is one history for the whole session**, newest first, whoever made the change.
6. **MCP lists 13 of the 27 tools.** The rest are found with `tools` and run with `call`.

## Five conversations

Each is a script that the tests play (`tests/conversations/`), with the answers it expects:

| File | What the agent does |
|---|---|
| `1-inspect.json` | finds out what is in a world, its limits and one entity |
| `2-edit.json` | tries a change, sees the mistake, applies, reads history, undoes |
| `3-run.json` | runs a second, reads logs, asks which system moved the car |
| `4-fail.json` | states a rule, sees it break, shows it again from the checkpoint |
| `5-fix.json` | tries two fixes side by side, applies one, runs on, replays the session |

Play one with `valk script tests/conversations/4-fail.json --scene tests/conversations/town.valk`.
