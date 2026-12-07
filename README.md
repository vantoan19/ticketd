# ticketd

ticketd is a local ticket workspace for people and their coding agents. Create a
ticket in the desktop app, ask an agent to post an update through the CLI, and
read it on the same ticket. Both interfaces work on the same computer, even
offline. Projects, Plans, linked Documents, and dependencies keep the context
with the work. Connect GitHub Issues, Linear, or another ticket source extension to
track issues from an external tracker. Run coding agents directly in native
Chats and Automations, or drive them through the CLI. Sync your workspace
across desktops through your own Google Drive or S3 bucket.

## Get started

[Try the interactive demo and browse the documentation](https://ticketd.dev/).

[Download the latest unsigned preview](https://github.com/vantoan19/ticketd/releases/latest).
Desktop installers include the matching CLI for macOS 26 on Apple Silicon,
Ubuntu 24.04 x86-64, and Windows 11 x86-64. macOS and Windows may warn on first
launch. Follow the [installation instructions for your platform](https://ticketd.dev/docs/install).

| I want to…                     | Start here                                                                                                                                                |
| ------------------------------ | --------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Use the desktop app            | [Quickstart: create your first ticket and post an update](https://ticketd.dev/docs/quickstart). Local tickets work without an account.                    |
| Use ticketd with an agent      | [Connect an agent](https://ticketd.dev/docs/agents/connect) or run [Native Chats and Automations](https://ticketd.dev/docs/agents/chats-and-automations). |
| Build or contribute to ticketd | [Set up a development checkout](docs/operations/development.md) and [find the code and checks for your change](CONTRIBUTING.md#where-to-start).           |

## Use ticketd with an agent

Make the [command-line tool](https://ticketd.dev/docs/install#command-line-tool) available in your
agent's terminal. In **Settings › Set up ticketd** (or **Settings › Agent skills**), install the
discovery skill for Claude Code or Codex, or run:

```sh
ticketd skills install --harness claude-code,codex
```

`ticketd skills get` prints the operating guide bundled with your executable.
`ticketd skills list` lists the available topics, including safe writes, project
context, and working in a ticketd Chat. Other harnesses can read the guides
directly. [Agent CLI skill installation](https://ticketd.dev/docs/install#agent-cli-skill)

## Documentation

| To…                                             | Read                                                                                                |
| ----------------------------------------------- | --------------------------------------------------------------------------------------------------- |
| Back up, restore, or share tickets as Markdown  | [Backup and export](https://ticketd.dev/docs/reference/backup-and-export)                           |
| Sync two desktops with Google Drive or S3       | [Workspace sync](https://ticketd.dev/docs/concepts/sync)                                            |
| Connect GitHub, Linear, or a custom extension   | [Ticket sources](https://ticketd.dev/docs/concepts/ticket-sources)                                  |
| Find tickets, post updates, or automate edits   | [CLI reference](https://ticketd.dev/docs/reference/cli)                                             |
| Understand where your data goes                 | [Privacy and local data](PRIVACY.md)                                                                |
| Understand ticketd's behavior and terminology   | [Product invariants](docs/product.md) and [domain glossary](GLOSSARY.md)                            |
| Explore the implementation or publish a release | [Architecture](docs/internals/00-architecture.md) and [release guide](docs/operations/releasing.md) |

## Contribute

Bug reports, documentation, accessibility feedback, platform testing, and code
changes are welcome. [Contribution guide](CONTRIBUTING.md) · [GitHub Issues](https://github.com/vantoan19/ticketd/issues) · [Security reporting](SECURITY.md) · [Code of conduct](CODE_OF_CONDUCT.md)

ticketd uses the [MIT License](LICENSE). Bundled components retain their own
licenses. [Third-party notices](THIRD_PARTY_NOTICES.md)

## Repository layout

The [component map](docs/internals/00-architecture.md#module-responsibilities) links each desktop, CLI, and core module to its source.
