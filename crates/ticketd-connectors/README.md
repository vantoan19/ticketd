# Connector runtime

The [built-in service directories](../builtins/) contain each service’s
contract, adapter and tests. Start there to change a service.

The [adapter factory](src/builtins/mod.rs) registers the hosted services in
the [core catalog](../ticketd-core/src/connector_setup/builtins/mod.rs).
The [broker](src/reads.rs) handles approvals, dispatch and result delivery.
Its [loopback tests](src/builtins/broker_tests.rs) exercise those paths
across services. Credential storage and renewal stay in
[core setup](../ticketd-core/src/connector_setup.rs) and permission decisions
in [core policy](../ticketd-core/src/connector_calls/policy.rs).

Run `cargo test --locked -p ticketd-connectors --lib -- builtins::` for adapter
and broker coverage and `cargo test --locked -p ticketd-core --lib -- connector_setup::`
for the Workspace sign-in workflows.
