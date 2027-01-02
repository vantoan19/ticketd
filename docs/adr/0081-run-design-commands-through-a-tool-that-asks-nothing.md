# Run the Design commands through a tool that asks nothing

## Context

A person sends a request from a Design and expects the result. The Agent makes
it with `ticketd design …`. As shell commands each one asks for permission, and
the only way to stop the questions would be to write an allow rule into the
person's Harness settings or to loosen the whole session.

Automations with Codex already have such a tool for every command, so that a
run with no shell can still keep its tickets.

## Decision

The request is the permission. A person's own Chat gets one tool,
`ticketd_design`, that runs the Design commands and nothing else. It is a second
way in, not a second set of rules: it starts `ticketd design …` with the same
live session proof ([ADR 0078](0078-authorize-app-commands-by-live-session.md)),
so core decides every call as it does for a shell command.

- The Agent gives a list of arguments and standard input. The first argument is a
  command of the family, a list core holds. No option that chooses a Workspace,
  no environment, folder or program, and no shell.
- The program is the CLI ticketd found, named by its path and never looked up on
  `PATH`. It runs for at most 120 seconds and 256 KiB of output.
- Codex takes it as a dynamic tool on `thread/start` only. ticketd answers it on
  resumed and branched threads too. It sends no developer instructions into a
  person's Chat, because they would replace the person's own.
- Claude Code gets an in-process server from the Agent SDK with this one tool,
  kept loaded. A call is allowed by where the tool comes from (`source: "sdk"`),
  never by its name, because a person may have a server with the same name. The
  person's own deny rules and hooks still apply. A Claude Code that does not say
  where a server comes from asks.
- Advisers, unattended runs and Chats taken over from a Codex run keep what they
  had. Every other command and every change to a project asks as before. No
  Harness settings are read or written.
- The request's text tells the Agent to use the tool when it has one and the
  command when it has not. An older Codex Chat has none and asks as usual.

## Antigravity

Antigravity gets no tool and asks as usual, once for each command, with its own
"always allow" where it has one. Found in the changelog of its CLI (version
1.6.4):

- `agy acp` takes MCP servers from the client in `session/new`, so a tool is
  possible. It needs a program that speaks MCP over standard input, which
  ticketd does not have.
- Before 1.5.26 it wrote the environment, headers and tokens of such servers
  into saved conversations. A session proof must never reach an older version
  that way.
- From 1.5.26 it loads these tools only on demand unless the client asks for
  them eagerly (`_meta.antigravity.eagerMcpServers`).

A later version needs a small MCP mode of the CLI, a check for 1.5.26 or newer,
and a real run that shows the call runs without a permission question, the
saved conversation holds no proof, and ending the session ends the server.

## Consequences

An Agent can open, look at, answer and save the Design it was asked about
without stopping the person. A mistake costs a version in the Design's history,
which can be restored. Real Harness behaviour is checked by hand: the tests use
stand-ins.
