# Built-in Connectors

Start in the directory for the service you are changing.

| Service                 | What lives here                                                                                                                                                                      |
| ----------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| [Atlassian](atlassian/) | Jira and Confluence share one sign-in and site selection.                                                                                                                            |
| [GitHub](github/)       | The contract presents readiness from the existing [GitHub CLI integration](../ticketd-core/src/source/github_integration.rs).                                                        |
| [Linear](linear/)       | API key and browser sign-in, issue tools and explicit [source key sharing](linear/contract/shared_source.rs). The [Linear ticket source](../ticketd-source-linear/) runs separately. |
| [Notion](notion/)       | Workspace verification, tool compatibility, pages, databases and comments.                                                                                                           |

## How the code fits together

Each directory has a `contract/` that defines how the service appears in
Settings and which tools ticketd has reviewed. Hosted services also have an
`adapter/` for sign-in, network calls and response handling. Keep service tests
beside the code they exercise. GitHub uses `gh` directly.

These are Rust modules. The [core catalog](../ticketd-core/src/connector_setup/builtins/mod.rs)
includes each contract. The [connector factory](../ticketd-connectors/src/builtins/mod.rs)
includes each adapter. The two module declarations use explicit paths so the
source for each service stays together while the CLI can compile core without
the desktop broker.

## Adding a hosted service

1. Add its contract and adapter here. Give it a stable wire name in
   `PluginConnectorId`, include it in `ALL` and define its sign-in behavior.
2. Implement the adapter in the factory. Check the same tool schemas at
   sign-in, discovery and diagnostics. Test the public tools separately from
   private account and status probes.
3. Run the catalog, adapter and desktop wire checks. Regenerate the desktop
   bindings when the list changes. Verify that Settings, the CLI and Automations
   agree on the service. Use a fresh folder name and test how an upgrade handles
   older custom Plugins with that name.

Keep credentials and approval policy in [core](../ticketd-core/src/connector_setup.rs).
Use the [shared broker](../ticketd-connectors/src/reads.rs) for dispatch.
