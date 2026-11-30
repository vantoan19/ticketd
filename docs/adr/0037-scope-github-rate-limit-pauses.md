# Scope GitHub rate-limit pauses

This decision supersedes the rate-limit rule in
[ADR 0028](0028-github-goes-through-the-github-cli.md). A device can use its
active GitHub CLI login alongside Project logins. A host-wide pause for one
credential's primary quota can stop a different Project's valid refreshes.

Scope a primary pause to the credential fingerprint, host, and API bucket.
Keep a secondary pause shared by requests for the same host and bucket in the
running process. GitHub can report throttling and exhausted primary quota in
the same response. Record both deadlines and honor each in its own scope.
[GitHub REST rate limits](https://docs.github.com/en/rest/using-the-rest-api/rate-limits-for-the-rest-api#exceeding-the-rate-limit)
and [GitHub GraphQL rate limits](https://docs.github.com/en/graphql/overview/rate-limits-and-query-limits-for-the-graphql-api#exceeding-the-rate-limit).

The pull request cache can persist a primary pause under the credential that
received it. A shared pause stays in memory, and a cache read in that process
can show its retry time without contacting GitHub. The credential itself
stays in the GitHub CLI's care.
