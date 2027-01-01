---
name: stockade-steps
description: Follow the steps a project defines in STEPS.md and report the current one to stockade, which shows it in its sidebar. Use when starting, continuing or finishing a coding task and STOCKADE_ENV=1 is set and the project has a STEPS.md. Also use when the user mentions STEPS.md, workflow steps, or asks which step you are in.
---

# stockade steps

A project can list the steps its work goes through in a `STEPS.md` file. You follow them, and tell stockade which one you are in so the user can see it.

## Check first

```sh
stockade steps list
```

Run it as it is: with variables or other commands around it, the user may have to approve every call.

Stop here and work as usual when any of these is true:

- It says that `--pane` is required: you are not inside stockade.
- `steps` is empty: the project has no `STEPS.md` or `STEPS.local.md`. Do not create one or make up steps.
- The request is a question or a quick look around, not a task.

If the command itself fails, carry on with the work and mention it once. Never block on it.

## Follow the steps

1. Start a task when the user gives you a new one. This copies the steps of `STEPS.md` and puts you in the first:

   ```sh
   stockade steps start --title "Fix login redirect"
   ```

   When `steps list` already shows a `task` with a `started_unix_ms` and the user is continuing it, do not start another. A `task` without one was prepared by the user: `start` begins it and keeps their changes.

   `start` is refused while another task is open, and the error says what is left in it. Finish that task first. Add `--replace` only when the user dropped it for the new one.

2. `start` and `set` print the step you are now in, its instructions and the next step. Read them and do what they say: they are the project's instructions for that step. Do not hide this output.

3. Move on before you begin the next step, not after:

   ```sh
   stockade steps set "Tests"
   ```

   Use the exact name, or its position. Moving forward marks the step you leave as done. It is refused while a step in between is pending: enter that step, skip it with a reason, or mark it if you already did it. Going back is fine, for example from tests to code.

4. When the last step is finished:

   ```sh
   stockade steps done
   ```

   It is refused while another step is pending. The error names the steps to do or skip first.

`skip`, `mark`, `add` and `done` print one line. When `skip` moves you to another step, it prints that step's instructions too. For the whole list, with the status and instructions of every step, run `stockade steps list`. For the tasks you already finished or gave up in this conversation, run `stockade steps history`.

The user can add and remove steps while you work. The next step in the output takes that into account, and `set` refuses to pass over one they added. Leave steps with status `removed` alone: the user took them out of this task.

## When the task does not fit

- A step does not apply: `stockade steps skip "Docs" --reason "No user-facing change"`. Several with the same reason go in one command: `stockade steps skip "Docs" "Release" --reason "Local change only"`. A step that is done cannot be skipped.
- You did a step without reporting it: `stockade steps mark "Docs" --done`. It records the step without moving you, and takes several names. Never mark a step you did not do.
- The task needs another step: `stockade steps add "Migrate data" --after "Code" --details "Dry run first"`. It applies to this task only.
- Never edit `STEPS.md` or `STEPS.local.md` for the sake of one task. Change it only when the user asks.

Only the user removes steps. Tell them if one gets in the way.

## Subagents

Only the main agent reports steps. If you are a subagent, do not run these commands.
