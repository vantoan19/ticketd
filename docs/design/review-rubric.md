# Visual review rubric and enforcement

Passing functional tests does not establish visual quality. Review complete workflows with realistic synthetic data in both themes before handing off any visible desktop change.

## Required visual set

- **Themes and viewports:** Light and dark in the running app across wide and narrow window widths (`1440 × 900`, `1280 × 800`, `1024 × 768`, and the `480 × 600` native minimum; test `390 × 844` in browser devtools when stressing narrow reflow). The automated visual runner (`apps/desktop/visual/instructions.mjs`) supports `1280px` and `480px` viewports.
- **Modes and state preservation:** Split, expanded, and single-pane detail modes, including returning to the exact prior list row and scroll position.
- **Content stress:** Short and multiline titles, long descriptions, code blocks, wide tables, Mermaid diagrams, updates, blockers, evidence, empty optional sections, and long filenames/labels.
- **Interactive states:** Bulk selection, open menus/pickers, reminder editing, duplicate dependency review, save errors with `Details`, external-change notices, keyboard focus, hover/selected/disabled/pending states, `200%` zoom, reduced motion, forced colors, and coarse pointers where touched.
- **External sources (when affected):** Open, closed, and unavailable externally owned tickets; a local ticket ready to publish; source filters; status transitions across groups.

## Acceptance questions

1. Does work content (ticket/Document/Chat title and body) lead the view ahead of optional forms?
2. Are typography roles, control heights (`28`/`32`/`40`/`48px`), gutters (`40`/`32`/`16px`), and row alignments consistent across screens?
3. Are existing relationships, blockers, evidence, and reminders discoverable without empty-form clutter or hidden accordions?
4. Is one primary action clear per action surface without turning secondary actions into primary fills?
5. Are all overlays opaque, legible, properly layered (`--popover`/`--surface` + shadow), and contained inside the viewport in both themes?
6. Are open selection, bulk selection, hover, keyboard focus (`outline` only), unread, and blocked states visually distinct?
7. Do long titles, filenames, code blocks, and tables wrap or scroll locally without triggering workspace-wide horizontal scrolling?
8. Do drafts, selection, focus, and scroll survive refreshes, navigation, pane resizing, and zoom changes?
9. Do failures use plain language (`describeFailure`) with an honest next step and keep raw diagnostics under `Details`?
10. Does the workflow remain usable with mouse, keyboard only, `200%` zoom, reduced motion, and forced colors?
11. For every ticket, is field ownership (`Local` vs. external source) and sync freshness unambiguous?

## Density and hierarchy checks

- Keep the `16px` root, `14/20` working panes and ticket list row titles (`25/32` for Ticket detail titles, `21/28` in panes up to 480px wide, `28/36` for Document titles), `12/16` captions, `32px` sidebar items, `48px` pane headers, `36px` ledger rows (`56px` Detailed, `52px` navigator), and `36px` quiet status group headers.
- Keep navigation on `--background` and the view inside one elevated `--surface` content panel with one subtle split boundary — no nested cards around list/detail panes.
- Keep `styles.css` as the sole token source and keep presentation changes out of domain/draft state.

## Mechanical checks

`./scripts/check` enforces token and component discipline automatically:

- **ESLint (`@shadcn/lint` + restricted syntax):** Rejects raw palette colors, arbitrary values, restyling shared components outside layout classes, dynamic/unreadable classes, native DOM `title` attributes, and raw `String(reason)` error rendering. Pre-existing suppressions in `apps/desktop/eslint-suppressions.json` may only shrink (`npx eslint --prune-suppressions` inside `apps/desktop`).
- **Token & type-scale tests:** `apps/desktop/src/test/design-tokens.test.ts` bounds raw colors, literal radii, and `!important` counts per stylesheet; `apps/desktop/src/test/type-scale.test.ts` enforces the type scale; focus/overlay guard tests reject `box-shadow` focus rings and stripped overlay shadows.
- **Visual lane ([ADR 0033](../adr/0033-run-desktop-design-checks-in-a-visual-lane.md)):** Desktop UI changes trigger the CI visual lane automatically via `scripts/ci-plan.mjs`.
