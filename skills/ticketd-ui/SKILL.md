---
name: ticketd-ui
description: Find, implement and review ticketd desktop UI using approved examples. Use when designing screens, changing shared components or checking a UI diff.
---

# Work on ticketd UI

1. **Find an example.** From the repository root after `npm ci`, run
   `npm run --silent find --workspace @ticketd/design-system -- save changes`.
   Substitute the task, a synonym or a component such as `ChoiceList`. Omit
   the query to list approved examples. The command rebuilds the local index
   and works without a server. Select a canonical story or report the gap.
2. **Inspect it.** Read the returned story, component and guidance in the
   checkout. Run `npm run design-system` and open the result URL. Identify
   required behavior, defaults and justified variations. Follow the
   [design map](../../DESIGN.md) when examples differ.
3. **Choose the scope.** Reuse the shared implementation or compose existing
   pieces. Follow [the UI rules](../../docs/agents/ui.md) for variants and
   feature-specific work. Bring a new shared component or pattern to human
   review. Get approval before changing established interactions, visual
   identity, tokens or mandatory rules.
4. **Maintain coverage.** Change production code and its examples together.
   Update controls, states, guidance and focused checks for each affected
   public behavior. Put component stories beside the implementation and
   cross-feature examples in `apps/design-system`. Keep exploratory work
   tagged `experimental`. On each approved story set `canonical`, `manifest`
   and `intent-*` tags for tasks and synonyms. Keep counterexamples,
   deprecated entries and unapproved variants outside recommendations.
5. **Review the impact.** Pass all changed UI paths to
   `npm run --silent find --workspace @ticketd/design-system -- --affected apps/desktop/src/components/ui/dialog-shell.tsx`.
   Inspect each affected group and check for runtime consumers outside
   static imports. Run relevant tests, then [repository checks](../../docs/agents/quality.md).
   Verify before and after in the browser and affected desktop screens
   with synthetic data using [the review rubric](../../docs/design/review-rubric.md).
6. **Hand off.** Regenerate the report with one `--check "command and outcome"`
   per verification and `--exception "rule, rationale, contexts, duration"`
   per significant exception. Open `target/catalog-review.json` in Developing
   with AI. Record the revision, story IDs and links, reused patterns,
   screenshots, exceptions and open checks in ticketd. Keep review exports
   out of Git.

## Optional local MCP

Set `STORYBOOK_MCP=1` before starting the catalog. Connect to
`http://127.0.0.1:6006/mcp`. Call `docs-list` with `withStoryIds: true` and
`docs-show-story` with the chosen `storyId`. Verify the ID against local
search. Use the local result if MCP is unavailable or disagrees.
