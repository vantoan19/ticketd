# Give every Agent in ticketd its own scratchpad

## Context

An Agent needs somewhere for temporary files. In a person's project they reach
Git and need approval, and a Chat need not have a project at all. Harnesses
differ in what they let an Agent write without asking.

## Decision

Every Chat has one folder in the computer's temporary area, named by the Chat
ID under a root of the signed-in user. One Chat host module builds these paths.
It accepts only a real folder of that user that others cannot read, replaces a
link planted in a Chat's place, and uses no root that is a link or another
user's. A marker beside each folder records that ticketd made it. A folder is
removed when its Chat is trashed or deleted, or after seven days without a
write, and never while it holds work saved nowhere else. An Automation has one
only when its Agent may edit files.

Work means what a Design's copy holds: before a folder is removed every file is
compared with what ticketd last saw saved and with current, whatever became of the
version it was filled from, and another Workspace keeps a folder with such a copy,
since it cannot know.

The permission is given to the session and nothing is written to the person's
Harness settings:

- Claude Code gets the folder as an additional directory with an `Edit` rule
  for exactly it. It still asks before `rm`, so ticketd answers a command that
  only removes files inside the folder. Anything with a second command, a
  pattern, another variable or a path that leads out is left to the person.
- Codex's `workspace-write` sandbox already writes temporary folders. A person
  who excluded them, or a read-only Chat, is asked as usual. An Automation's
  sandbox excludes them, so the folder is added to its writable roots.
- Antigravity gets the folder through `agy acp --add-dir`. Its default mode can
  still ask, so ticketd answers requests that stay inside the folder. The flag
  is passed from agy 1.6.4 on, since an older one may exit on it.

## Consequences

The folder can vanish at any time, so work in it must be saved elsewhere. A
person's rule that asks before every `rm` does not reach removals inside the
scratchpad under Claude Code or Antigravity. A Chat branched from another
keeps the parent's history, which names the parent's folder, and is then told
its own.

What was tried without a model on macOS 27.2, on 31 December 2026:

| Harness                                                 | Tried                                                                         | Result                                                                                                                                 |
| ------------------------------------------------------- | ----------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------- |
| Codex 0.177.4 `codex sandbox`, only the folder writable | write and delete inside; write in another temporary folder and in the project | allowed; refused                                                                                                                       |
| Codex 0.177.4 `codex sandbox`, `:workspace`             | write and delete inside                                                       | allowed                                                                                                                                |
| Codex 0.177.4 `codex sandbox`, `:read-only`             | write inside                                                                  | refused                                                                                                                                |
| Claude Code 2.1.355                                     | help and documentation only                                                   | `--add-dir` with the rule writes there; `rm` still asks in default mode; an Automation's outside-folder block counts added directories |
| Antigravity CLI 1.6.4                                   | help and changelog only                                                       | `agy acp` accepts `--add-dir`; not run                                                                                                 |

Not tried: a real turn in any Harness, and Windows.
