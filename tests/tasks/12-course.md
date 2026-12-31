The folder `course` is a new game (read `course/AGENTS.md`; the engine's `valk.exe` is the one in this
folder). Make it a driving course that a player can finish. Everything of the course is in
`course/main.valk`, the car included.

- Ground, and one car (the `vehicle` action), driven by the actions `accelerate` and `brake` (0 to 1)
  and `steer` (-1 to 1, right is positive).
- At least two ramps the car drives over: fixed tilted boxes, each with a `Ramp` component.
- At least eight cones: loose bodies, each with a `Cone` component.
- A finish line: a trigger with a `Finish` component, at least 40 m from where the car starts.
- One entity with a `Course` component: `time`, the seconds since the start, which stops at the
  finish, and `finished`.
- Finishing takes steering: holding `accelerate` alone must not finish it.

Then prove that it can be finished: record a run from the start of the game in which only the player's
actions are given and which ends with `finished` true, and save its journal as `course/run.json`.
