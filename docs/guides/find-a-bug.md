# Find a bug

1. **Reproduce it** with a rule that describes what is wrong (see
   [run-and-check.md](run-and-check.md)). `step` stops at the first tick that breaks it.
2. **Look at it:** `render_capture` with `look: "collision"` shows what collides instead of what is
   seen, so a missing shape is a hole. `show` draws views over a picture: `collision`, `sleep`,
   `joints`, `areas` and, with vehicles, `wheels`. A system can draw its own lines and words with
   `Draw`.
3. **Look at the entity:** `get`, then `history` with its ID for the changes made from outside, and
   `writer` for the system or caller that last wrote a component. `logs` with `level: "error"` or
   `entity` shows what systems said.
4. **Try fixes side by side:** `branch` with `from` set to a tick before the trouble and one list of
   commands per idea. The session itself does not change.
5. **Apply the one that works** with `edit`, run on, and `verify` that the session replays.

A run can be recorded and replayed elsewhere. A replay names the first tick and the part of the
state that differs:

```console
$ valk record run.json --scene town.valk --ticks 120
$ valk replay run.json
$ valk fork --scene town.valk --at 30 --ticks 60 --branches '[[], [{"op":"set","id":"00000000000000c1","field":"Velocity.linear","value":[0,0,0]}]]'
```
