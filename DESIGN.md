# ticketd interface design

This guide maps ticketd's desktop design system and cross-cutting UI rules. Dimensions are logical CSS pixels at 100% zoom; minimum heights must grow for wrapped text and accessibility settings.

Use [GLOSSARY.md](GLOSSARY.md) for domain terms, [docs/product.md](docs/product.md) for behavior, [docs/internals/00-architecture.md](docs/internals/00-architecture.md) for technical boundaries, and [docs/agents/ui.md](docs/agents/ui.md) for the implementation workflow. Canonical token values live in [`apps/desktop/src/styles.css`](apps/desktop/src/styles.css); shared components live in [`apps/desktop/src/components/ui`](apps/desktop/src/components/ui/).

## Visual character and emphasis

The interface is composed, legible, and predictable — built from a neutral light/dark palette adapted from the Vercel design language analysis ([design-bites](https://github.com/educlopez/design-bites/blob/main/design-mds/vercel.com/DESIGN.md)) with ticketd's **Paper & Dot** and **Edge-to-Edge Hairline** conventions:

1. **Work content** (ticket titles, descriptions, updates, Chat replies) holds the strongest text contrast and largest screen share.
2. **Context** (status, Project, Plan, relationships, evidence) stays readable and close to the work without boxing every section into a card.
3. **Operations** (follow, reminders, filters, editing controls, admin actions) use compact triggers and reveal forms on demand.

Group with alignment and spacing first; use shadow boundaries only where navigation, scrolling panes, or floating overlays meet. Give each action surface one primary action, and keep color to small status dots, WCAG-safe semantic icons, and tag markers — never pastel button walls or colored status panels. Concentric surface framing (`--radius-tray` 14px → 4px bezel → `--radius-sheet` 10px → 4px mat → `--radius` 6px), the Dark Mode lighter-on-elevation ladder (`#151515` → `#1a1a1a` → `#1c1c1c` → `#252525` → `#2f2f2f` with WCAG-safe inks), and `.q-scroll` quiet overlay scrollbars are defined in [`docs/design/foundations.md`](docs/design/foundations.md).

## Design-system levels

Build bottom-up: a piece may use lower levels, never higher ones. Interactive components wrap Radix primitives and never expose raw Radix styling to features.

| Level                     | Owns                                                                 | Location                                                            |
| ------------------------- | -------------------------------------------------------------------- | ------------------------------------------------------------------- |
| 0 · Tokens                | Named color, type, spacing, radius, shadow, and motion values        | [`apps/desktop/src/styles.css`](apps/desktop/src/styles.css)        |
| 1 · Base components       | Single-purpose primitives with no ticketd words                      | [`apps/desktop/src/components/ui`](apps/desktop/src/components/ui/) |
| 2 · Composite components  | Content-agnostic slot compositions (headers, menus, dialogs, cards)  | [`apps/desktop/src/components/ui`](apps/desktop/src/components/ui/) |
| 3 · Product components    | ticketd-aware recipes (`StatusIcon`, `TicketRow`, pickers, Activity) | [`apps/desktop/src/features`](apps/desktop/src/features/)           |
| 4 · Layouts & 5 · Screens | Shell, splits, management pages, Settings, Chats, First run          | [`apps/desktop/src`](apps/desktop/src/)                             |

## Where each rule lives

| When changing…                                                                                                                                                                    | Read                                                                   | Legacy section refs  |
| --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------- | -------------------- |
| Colors, light/dark themes, Paper & Dot, StatusIcon/PlanRing, typography, spacing, shadows, focus, tooltips, or tag appearance/icons                                               | [`docs/design/foundations.md`](docs/design/foundations.md)             | §§1–4                |
| Shared components, Edge-to-Edge Hairline footers, button placement matrix, menus/popovers/pickers, dialogs, or lint debt                                                          | [`docs/design/components.md`](docs/design/components.md)               | §11                  |
| Shell geometry, responsive rules, ways back, Places, Tickets, Documents/Markdown, Plan Overview, Project Instructions, Native Chat, First run, errors, motion, shortcuts, or zoom | [`docs/design/layout-and-motion.md`](docs/design/layout-and-motion.md) | §§5–10, §12, §§15–16 |
| Pre-handoff visual checks, density/hierarchy checks, acceptance questions, or mechanical token/lint enforcement                                                                   | [`docs/design/review-rubric.md`](docs/design/review-rubric.md)         | §§13–14              |

## Quick invariants

- **Tokens only:** Never add raw hex colors, literal radii, arbitrary spacing/type classes, or native DOM `title` attributes (`./scripts/check` enforces `@shadcn/lint`, `design-tokens.test.ts`, and `type-scale.test.ts`). Opt scrolling panes into `.q-scroll` rather than setting `scrollbar-width` or `scrollbar-color`.
- **One error language:** Surface failures through `describeFailure(error, action)` in plain language with raw diagnostics behind `Details`; never show raw `String(reason)` text.
- **Refined motion:** No-bounce springs, subtle blur fades, and instant resolution under reduced motion, key repeat, rapid clicks, and panel resize.
- **State preservation:** Layout switches, pane resizes, and background refreshes never destroy drafts, selection, focus, or scroll position.
- **Keep debt shrinking:** `apps/desktop/eslint-suppressions.json` and the raw-value counts in `apps/desktop/src/test/design-tokens.test.ts` may only stay equal or drop.
