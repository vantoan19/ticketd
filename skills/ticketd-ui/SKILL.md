---
name: ticketd-ui
description: Find approved desktop examples when designing, implementing or reviewing ticketd UI.
---

# Find a desktop example

From the repository root after `npm ci`, search by task or component name.
The command rebuilds the local Storybook index. It works with MCP disabled.

```sh
npm run --silent find --workspace @ticketd/design-system -- save changes
```

1. Match the intent to a canonical result. Try another term such as `submit form`
   or `Button`, or omit the query to list approved examples. If none fit, follow
   [the design map](../../DESIGN.md) and identify the gap in your review.
2. Read the returned source and guidance in this checkout. Run `npm run design-system`
   to open the story URL. Verify the interaction, permitted variations and
   relevant states against [the review rubric](../../docs/design/review-rubric.md).
3. Report the example ID and the behavior you checked. Treat other catalog
   stories as exploratory or test coverage.

## Publishing examples

Only mark a reviewed story with both `canonical` and `manifest`. Add
`intent-*` tags for its tasks and synonyms. Keep those tags on each approved
story so new variants, experiments and counterexamples stay out of recommendations.

## Optional local MCP

Set `STORYBOOK_MCP=1` before starting the catalog, then connect to
`http://127.0.0.1:6006/mcp`. Call `docs-list` with `withStoryIds: true` and
`docs-show-story` with the chosen `storyId`. Check the ID against the local
result and use that result if the server is unavailable or disagrees.
