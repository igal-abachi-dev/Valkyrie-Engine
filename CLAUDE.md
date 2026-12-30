@AGENTS.md

## Claude Code

- **Unreal or Unity questions:** ask the `reference-reader` subagent. Do not open `OSS/UnrealEngine-ue6-main` or `OSS/UnityCsReference-master` yourself in a session that writes engine code.
- **Before calling a task done:** ask `engine-reviewer` to check the change if it touches the World, unsafe code, C++ or a public interface.
- **Before touching physics or graphics code:** load the `physx` or `graphics` skill. They hold the settings and traps we paid for in the spikes.
- **No git worktrees:** do not use `isolation: worktree` for subagents or the worktree tools. They create branches, and git belongs to the person.
- Personal or machine-specific notes go in `CLAUDE.local.md`, which is not committed.
