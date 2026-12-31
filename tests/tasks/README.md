# Tasks for fresh agents (M2-12, and M3-10 from 11 on)

Each file here is what one agent is told. The starting files and the checks are in
`xtask/src/tasks/`, where the agent cannot see them.

```
cargo xtask tasks --self-test          every check fails untouched and passes solved
cargo xtask tasks 01 07                run agents on these tasks (uses your tokens)
cargo xtask tasks --all
```
