# GitHub sign-in uses the GitHub CLI

Ticketd uses the person's GitHub CLI login for one built-in integration per
device. Ticketd previously accepted its own GitHub token override. Using the
GitHub CLI as the credential source gives both tools the same accounts and
hosts.

## Sign-in and requests

Sign-in runs `gh auth login --web`. Ticketd retrieves the active credential
using a bounded, non-interactive `gh auth token --hostname HOST` call.
A Project can pin another GitHub CLI login on that host. Ticketd adds
`--user LOGIN` and clears ambient token overrides for that lookup. If the
login is unavailable, its requests stop with an explanation. The active
login continues to honor the token environment variables supported by `gh`.
Ticketd keeps credentials in memory for the workflow and keeps them out of
storage, logs, and diagnostics.

Ticketd sends API requests directly with a bounded HTTPS client. The client
returns redirect responses without following them. The connector can follow
a GET redirect after checking that the destination stays on the configured
HTTPS origin and under its API root. This preserves repository moves without
allowing an authenticated request to change host, port, or scheme.

## Refresh cost and outcomes

Batch GitHub reads with GraphQL and use conditional REST reads where
supported. Reuse the cached representation on an authenticated `304`. Share
the credential between the account check and the requests in a workflow.

Retry idempotent reads only. Primary rate limits pause requests for the selected
credential, host, and API bucket until reset. The in-memory pause uses the
credential fingerprint. Secondary throttles can pause all credentials for the
host and API bucket in this process. A publication POST stops at the first
response. If a redirect or transport failure leaves the outcome uncertain,
Ticketd keeps the attempt pending and uses its existing recovery workflow
before another send.

## Integration

One built-in GitHub integration per device holds the issue import repository
list, with optional filters per repository. Routing uses the
[Project remote](0021-route-external-tickets-to-projects-by-project-remote.md).
Source extensions keep their connections.

Workspace format 110 consolidates GitHub connections without changing ticket
identity or authority. Discovery filters and refresh coverage stay specific to
each repository. Publication recovery retains the original site, account
identity, and tracker clock. The format step saves legacy account and rule
candidates without invoking the GitHub CLI. A later account check reconciles
them with the verified active login and reports cases that require review.
