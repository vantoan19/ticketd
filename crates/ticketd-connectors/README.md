# Built-in Connectors

Start in the service directory for the Connector you are changing. `mod.rs`
checks sign-in, `calls.rs` maps reviewed tools to requests and service replies
to results, and their tests live alongside them.

- [Linear](src/builtins/linear/) supports a pasted API key or browser sign-in.
  [Sharing a source key](../ticketd-core/src/connector_setup/builtins/linear/shared_source.rs)
  requires an explicit choice. The [Linear ticket source](../ticketd-source-linear/)
  runs separately.
- [Notion](src/builtins/notion/) verifies the workspace and maps page,
  database and comment tools.
- [Atlassian](src/builtins/atlassian/) shares one sign-in and site selection
  across Jira and Confluence.
- [GitHub](../ticketd-core/src/connector_setup/builtins/github/) displays the
  existing [GitHub CLI integration](../ticketd-core/src/source/github_integration.rs).
  It uses `gh` without a separate MCP adapter.

The matching [core service directories](../ticketd-core/src/connector_setup/builtins/)
own service descriptions and reviewed tool definitions. Keep credential
storage and renewal in [core setup](../ticketd-core/src/connector_setup.rs)
and permission decisions in [core policy](../ticketd-core/src/connector_calls/policy.rs).
The [desktop broker](src/reads.rs) handles approvals, dispatch and result
delivery. Its [loopback tests](src/builtins/broker_tests.rs) exercise those
paths across services.

Run `cargo test --locked -p ticketd-connectors --lib -- builtins::` for adapter
and broker coverage, and `cargo test --locked -p ticketd-core --lib -- connector_setup::`
for the Workspace sign-in workflows.
