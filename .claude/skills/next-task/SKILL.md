---
name: next-task
description: Pick, carry out and close one task from backlog.md. Use when asked to start or continue engine work, to work on a milestone, or when given a task ID such as M1-03.
argument-hint: "[task ID, or nothing for the next one]"
---

# Work on one backlog task

Task asked for: $ARGUMENTS

Do this only when the person has asked for engine work to start. Questions about the backlog are not a request to start.

## 1. Choose

- With an ID: check that every task in "Depends on" is Done. If not, say which are missing and stop.
- Without one: take the most urgent task that is To do, whose dependencies are all Done, and whose crate has no other owner. Name it and say why it is next.
- Size L: split it into smaller subtasks in `backlog.md` before writing code.

## 2. Understand

Read only what the task needs: the task itself, the parts of `PLAN.md` it touches, the files under "Start from", and the matching section of `spikes.md`. "Watch out" lists mistakes we have already made once.

Then say in a few lines what you will build and how you will know it works.

## 3. Claim

Set Owner and "In progress" for the task and its first subtask in `backlog.md`.

## 4. Build, one subtask at a time

1. If the task is an interface review: write types, signatures, tests and example programs only. Show them and wait for a yes.
2. Write a test that fails for the right reason.
3. Write the smallest code that passes it.
4. Run the checks from `AGENTS.md`.
5. Mark the subtask Done in the same change.

Stop and ask when you need another crate's interface changed, a new dependency, or a decision the plan does not cover.

## 5. Close

Go through "Done when" line by line. For each line, give the command you ran and its result. A line without evidence is not done.

- Numbers: follow the `measure-speed` skill and record them.
- A result that changes the plan goes into `spikes.md` first, then `PLAN.md`.
- "Review: You": set In review and list what the person should look at. Otherwise set Done.

## 6. Report

What works now, the evidence, what was not tested, and which tasks this unblocks. Then the changed files and a suggested commit message.

Stop there. The person reviews and commits before the next task starts.
