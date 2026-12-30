---
name: fresh-agent-test
description: Test whether an agent that has never seen the engine can do a real task with it, using hidden checks. Started by the person only, because it uses their token budget.
argument-hint: "[the task or the part of the engine to test]"
disable-model-invocation: true
---

# Give a fresh agent a real task

To test: $ARGUMENTS

The question is not whether the agent is clever. It is whether our interface, errors and documentation let it succeed. `spikes/18-agent-test` is a worked example.

## Prepare

1. **Task:** one goal, the files it may change, how it can check its own work, and when it is finished. No hints about traps you know of.
2. **Fast check:** it must be able to test itself in seconds. In spike 18 this mattered most: the agent ran its program over 100,000 times.
3. **Hidden check:** cases it does not see, with a program that gives pass or fail. Write it before the agent starts.
4. **Starting point:** the harness runs and fails for the right reason with an empty solution.
5. **Protected files:** record their hashes, and keep a copy of the harness.

Tell the person the task, the number of agents and that it uses their tokens. Start after a yes.

## Run

- A fresh agent, not a fork: it must not know this conversation.
- Its own plain copy of the folder, without `OSS/` and made without git.
- Do not help. A question it has to ask is a finding.
- Ask it to report what was surprising, wrong or undocumented.

## Grade

1. Check that the protected files are unchanged.
2. Read the solution for tricks that pass the check without doing the task.
3. Build it yourself, and run the hidden check yourself. Do not take its own results as proof.
4. Check its complaints against the code before writing them down as facts.

## Record

In `spikes.md`: task, passed or not, tries, time, tokens, what confused it, and the limits of the test. One agent on one task is an example, not a success rate. Turn each confirmed complaint into a subtask in `backlog.md`.
