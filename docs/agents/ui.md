# Interface work

Start with [`DESIGN.md`](../../DESIGN.md) for the design-system map and follow its links into [`docs/design/`](../design/foundations.md) (`foundations.md`, `components.md`, `layout-and-motion.md`, `review-rubric.md`). Every desktop screen builds on two sources of truth:

- **Tokens:** the token blocks in [`apps/desktop/src/styles.css`](../../apps/desktop/src/styles.css) for colors, typography, spacing, radii, shadows, and motion in light and dark.
- **Components:** [`apps/desktop/src/components/ui`](../../apps/desktop/src/components/ui/), Radix-backed shadcn/ui copies restyled with those tokens.

## Steps

1. **Find the component.** Use [ticketd-ui](../../skills/ticketd-ui/SKILL.md) to find an approved example by task or component name. Check `components/ui` and [`docs/design/components.md`](../design/components.md) before writing new UI. Extend an existing component with a named variant when anatomy and behavior match; build one-off pieces in the feature and promote on a second real use.
2. **Style with tokens.** Take every color, radius, shadow, font size, and motion duration from a semantic token in `styles.css`. Keep feature stylesheets to layout (`position`, `size`, `spacing`, `grid`). Ask the user before adding a new token.
3. **Check.** Run `./scripts/check` and fix every lint or token violation. Inspect the running app in both light and dark themes against [`docs/design/review-rubric.md`](../design/review-rubric.md), and include before/after screenshots with synthetic data when handing off a visible change.

Done when `./scripts/check` passes with `apps/desktop/eslint-suppressions.json` and the counts in `apps/desktop/src/test/design-tokens.test.ts` unchanged or lower, and the screen has been verified in both themes.

## Existing debt

Pre-existing findings live in `apps/desktop/eslint-suppressions.json` and `apps/desktop/src/test/design-tokens.test.ts`. Both only shrink: whenever a change resolves an older finding, prune it in the same change (`npx eslint --prune-suppressions` in `apps/desktop`, or lower the count).
