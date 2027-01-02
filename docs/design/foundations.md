# Design foundations

Canonical hex, pixel, shadow, and spring definitions live in [`apps/desktop/src/styles.css`](../../apps/desktop/src/styles.css). This document defines semantic roles, usage boundaries, and visual invariants that the CSS file alone does not explain.

## Composition and approved deviations

- **Flat documents:** Do not wrap individual properties, empty states, or relationship sections in cards. Reserve elevated cards for decision cards, management summaries, Board cards, and floating overlays. Separate document sections with space and headings, never horizontal rules.
- **Quiet chrome:** Ticket status group headers are quiet 36px rows without bands or rules. Code blocks and recessed notices use `--recessed`. Docked panels share the workspace canvas.
- **Approved deviations from the Vercel reference:**
  - The sidebar is 260px wide. Its rows are 30px high with a 1px gap, in 14px/20px Geist ink at weight 400, current or not. Group labels (`Projects`, `Plans`, `Context`) are 14px/20px secondary text. Counts are 13px/18px secondary text, search hints 12px, and icons use `--icon-foreground`.
  - Single-status views (e.g. `Ready` or a single-status filter) omit status group headers and render a one-line caption under the pane title.
  - Tag pills carry a shadow-boundary ring (`--shadow-border-base`) so they remain distinct in dark mode; links use `--link-foreground`, and a link inside reading text or a form the quieter `--quiet-link-foreground`.
  - A selected option tile has a 1px `--foreground` edge and a filled radio mark. In Settings it uses a 2px `var(--primary)` edge on `--surface` with a primary-ringed radio mark.
  - The unlinked project choice is always labeled **"No project"** (never "None" or "Unassigned").

## Color roles and themes

- **Surface hierarchy.** Use `--background` and `--surface` for the shared canvas and docked panels. Both resolve to white or #101010. Divide neighboring panes with `--border` and use `--hairline` between related rows. `--recessed` identifies editable fields and quiet wells. `--card` identifies a card in a collection. `--popover` and `--shadow-menu` separate floating layers from the docked surface. `--hover` marks a transient highlight and `--accent` marks selection.
- **Text hierarchy.** Use `--foreground` for titles and prose, `--muted-foreground` for labels and metadata, and `--disabled-foreground` for disabled labels. Use `--placeholder` for example input. Keep informative text at or above 4.5:1 against its surface. `--faint` is decorative.
- **Semantic actions and Paper & Dot.** The primary action uses `--primary` and `--primary-foreground`. Use `--destructive` on neutral surfaces and `--error-foreground` on `--error-surface`. Pair small status dots with words. Use `--icon-positive` and `--icon-caution` for informative leading icons in both themes.
- **Automation canvas exception:** Step cards use a quiet icon tile for each step kind, with If in `--violet` and Change ticket in `--teal`, and step run states are always paired with visible text labels.
- **Theme switching and startup:** Theme preference (`System` default, `Light`, `Dark`) applies at `:root` (`data-theme="dark"`) immediately without reload; `[data-theme-preview="light"|"dark"]` scopes preview subtrees using tokens (never `dark:` utilities inside previews). A blocking startup script applies the stored theme before modules load while the native window stays hidden until painted (with a 5s native watchdog fallback).

## Status, Plan progress, and Sync indicators

- **`StatusIcon`:** Custom 16-unit SVG family (16px rows/headers, 14px cards/chips, 12px min; never uses Lucide stroke): empty circle (`Todo`), right-half pie (`In progress`), three-quarter pie (`In review`), solid disc with surface check (`Done`), circle with slash (`Canceled`), circle with equals (`Duplicate`, always naming its canonical ticket). Moving states use `--foreground`, Todo/Done use `--muted-foreground`, Canceled/Duplicate use `--disabled-foreground`. Status changes sweep clockwise (`--dur-4`); Done fills and draws its check (`--dur-settle`, `--motion-swift`); initial mounts and history stay still. The `status` kind decides the shape; an optional `color` (one of the tag colors) replaces the kind’s own color.
- **Status dots (one meaning everywhere, never shown without words):**
  - **Green (`--status-ready`):** Ready, synced, open external source.
  - **Orange (`--status-blocked`):** Needs you, Source unavailable, unrecognized tracker state, unresolved publication: a person is needed.
  - **Red (`--error-foreground`):** Blocked and failed, as a small dot with gray words. Also the dot beside **Recording** while the screen is recorded.
  - **Blue (`--status-unread`):** Unread item or unseen finished Chat.
  - **Teal (`--teal`):** Monitoring (Chat waiting on finite background tasks).
  - Transient or settled states (`Refreshing GitHub…`, `Closed on GitHub`) use words without a dot. Current PR check failures use a red cross + word; historical check failures use a neutral cross.
- **`PlanRing` and `PlanSplitBar` (`features/plans`):** Consume whole-Plan `PlanCounts` across non-trashed countable tickets (`Todo + In progress + In review + Done`; `Canceled` and `Duplicate` excluded). Announce `"<Plan>, <done> of <countable> done, <moving> moving"`.
- **Sync status indicator:** 6px corner dot prioritizes Needs attention (`--status-blocked`) → Offline (`--status-neutral`) → Syncing/pending uploads → Synced (`--status-ready`) → Setup (`--status-neutral`); arrows rotate whenever sync or refresh is active (still under reduced motion). The sidebar footer draws no dot for a neutral state (Offline, Setup); the button's accessible name carries it.

## Typography

- **Families and weights:** Local Geist Sans (real `400`, `500`, `600` faces — never synthesize `550`, `650`, or `700`) for UI and prose; Geist Mono for references, paths, commands, and code. Prose wraps with `text-wrap-style: pretty`; headings use `balance`.
- **Root and working roles:** Keep root `16px` for `rem` math; `body`, dialogs, sheets, popovers, and menus default to the `13px/18px` working role (`--text-ui`), never shrinking the workspace to a 13px root. Minimum text size is `12px` (`--text-caption`).
- **Each kind of page has its own scale.** Do not apply one size to every page. Read the values from the named tokens in `styles.css`:

  | Page                                                | Title                                                 | Text people read                                            | Rows and labels                      |
  | --------------------------------------------------- | ----------------------------------------------------- | ----------------------------------------------------------- | ------------------------------------ |
  | Board and card collections                          | 14/20 medium on the card                              | –                                                           | 12/16 details                        |
  | Lists (tickets, Plans, Projects, Automations, runs) | 14/20 regular on the row (`--text-row`)               | –                                                           | 13/18 (`--text-ui`)                  |
  | Ticket and Plan                                     | 24/32 (`--text-ticket-title`), 20/28 in a narrow pane | 14/23 (`--text-body`), 16/24 for the lead line of an update | 13/18, section headings 16/24 medium |
  | Chat                                                | 14/20 regular for the main Chat title                 | 15/22 regular and medium                                    | 15/22 Steps, 13/18 supporting text   |
  | Document                                            | 28/36 regular (`--text-doc-title`)                    | 15/25 (`--text-doc`), headings 18/26                        | 13/18                                |
  | Settings                                            | 24/28 regular                                         | 13/18                                                       | 13/18                                |
  | First run and recovery                              | 28/36 regular (`--text-hero`)                         | 14/20                                                       | 13/18                                |

- **One line, one size.** Separate the parts of a line with color, not size. Selected, hovered and current rows never change weight, except the current row of the All tabs menu, which is medium.
- **Inline code:** Use regular Geist Mono 13/20 with the recessed fill and inset tray hairline. Each wrapped fragment keeps the same inset edge and corner radius in reading and rich editing.
- **Shortcuts in text:** Use boxless Geist Mono `ButtonKeyHint` (`12px`) inside buttons; reserve boxed `<Kbd>` chips for tooltips, standalone shortcut tables, and palette/capture footers.

## Spacing, sizing, icons, and tooltips

- **Chat type and selection.** Use `--text-conversation` and `--text-conversation-line` for 15/22 prose and Steps, and `--text-entry` and `--text-entry-line` for 26/34 regular New Chat and Home headings. Rows and supporting text keep the row and UI roles. Use `--chat-selection` for the lighter Chat selection and person-message fill. The fill follows the desktop theme and increased contrast, while interactive hover, pressed, and focus keep their distinct roles.
- **Control heights.** `--control-height` defines the 28px row and feeds the existing `--header-control-height` alias. Use the 48px `--pane-header-height` for pane headers. Larger existing control variants remain available for forms and prominent actions.
- **Coarse pointers:** Expand interactive targets (buttons, chips, inputs, board card metadata rows, Chat row More) to a real `44px` minimum without overlapping neighbors or altering fine-pointer geometry. Switches keep their 36px × 20px track inside the 44px hit box.
- **Icons:** Use [`DesktopIcon`](../../apps/desktop/src/components/ui/desktop-icon.tsx) with an approved name from the [case-sensitive registry](../../apps/desktop/src/assets/icons/icons.json). Use the 16 px default in navigation and ordinary controls, 14 px in compact metadata and 20 px in standalone actions. Tabs, Chat rows and the Chats and Automations headers use 15 px, and the icon tile of a Settings row 18 px. Keep the 24-unit drawings and their stroke details intact. Use a semantic foreground color so the icon inherits it in both themes.
- **Icon accessibility:** Leave a glyph decorative alongside a visible label. For an icon-only action, give `IconButton` a verb or action label. Its accessible name and tooltip belong to the button. Keep a 44 px target on coarse pointers. Use `DesktopIcon`’s `label` for a meaningful standalone glyph without surrounding text.
- **Icon migration:** Move each existing static Lucide icon to its approved name when you adopt the owning control or surface. Aliases share the canonical drawing and preserve their registered spelling. Keep the existing renderers for animated progress, portraits, service marks and other specialized glyphs such as `StatusIcon`. Compare sizes and names in [Components / Icons](../../apps/design-system/Icons.stories.tsx).
- **Radii.** Use `--radius` (7px) for small controls, `--radius-card` (9px) for cards and `--radius-panel` (12px) for groups and floating layers. `--radius-sheet` resolves to the panel role. Inner segments use 5px, trays use 14px and pills use `--radius-pill`.
- **Tooltip contract:** One dark chip in both themes (`--tooltip` / `--tooltip-foreground`, 12/16, max 240px wrapping, no arrow, `--shadow-tooltip`), backed by one app-level provider (`400ms` initial delay, `300ms` warm-skip window). Opens on hover or keyboard focus only (never on focus returned by a closing overlay), closes when a menu/dialog opens, and is non-hoverable so adjacent icons stay reachable. Never mount empty tooltips, never use native DOM `title` attributes (banned by lint), and never place essential explanation exclusively inside a tooltip.

## Shadows, overlays, and focus

- **The sheet's shadow:** `--shadow-pad` is the lift of Scratchpad's blank sheet only: light `0 2px 6px #0000000d, 0 38px 44px -18px #0000004d`, dark `0 2px 6px #0004, 0 38px 44px -18px #000000d0`.
- **A Design's canvas:** `--screen-paper` and `--screen-edge` are a screen's white sheet and its edge, and `--paper-ink` the ink on white paper, in both themes; `--shadow-screen`, `--shadow-screen-hover` and `--shadow-screen-open` lift a screen at rest, under the pointer and when open; `--shadow-canvas-notice` lifts a notice over the canvas; `--desk-lights-out` is the dimmed desk around a screen.
- **Shadow-based boundaries:** Use shadow rings (`--shadow-border-base`, `--shadow-card`, `--shadow-card-lift`, `--shadow-tray`, `--shadow-sheet`, `--shadow-sheet-hover`, `--shadow-paper-button`, `--shadow-menu`, `--shadow-pad`, `--shadow-large`, `--shadow-modal`) instead of stacking CSS borders with matching shadows. Every portaled overlay must declare an explicit opaque background and foreground (`--popover` or `--surface`), and no stylesheet may strip an overlay's shadow.
- **Quiet overlay scrollbars (`.q-scroll`):** Opt scrolling panes into `.q-scroll` so the thumb stays transparent at rest (`--scrollbar-thumb-idle`) and reveals only on container hover, `.is-scrolling` (`--scrollbar-thumb-hover`), or direct thumb hover (`--scrollbar-thumb-active`). Implement `.q-scroll` using `::-webkit-scrollbar*` rules only — never set `scrollbar-width` or `scrollbar-color`, which turn custom WebKit scrollbars off in Chromium. Chromium redraws a thumb only when its scroller itself changes, so a hover or scrolling state must also change a property of the scroller that shows nothing (`column-rule-color` in `styles.css`).
- **Outline-only focus.** Use `--focus-outline-width` with `--ring` and the matching offset. Use `--focus-outline-inset` for scrolling rows and `--focus-field-outline-width` with `--input-focus` for fields. The Chat message box marks focus with its caret and a stronger `--control-boundary` edge instead. Preserve elevation on pointer focus and keep system-visible outlines under forced colors. The retired `--focus-ring` treatment retains its two-layer shadow value for compatibility reads.

## Tag appearance, groups, and icons

- **Shared vocabulary and looks:** Every tag starts `Neutral` and may choose `Red`, `Orange`, `Yellow`, `Green`, `Teal`, or `Purple` (≥ 4.5:1 text, ≥ 3:1 meaningful outlines in both themes) plus an optional one-line description. Each tag group (and `Other tags`) picks one look: `Dot`, `Outline`, `Tint` (default for new groups), or `Solid` (`Other tags` defaults to `Dot`).
- **Pill geometry:** 20px high (`2px 8px` padding) on list rows and board cards; 22px high (`3px 8px`) in ticket properties; 16px caption with 4px marker gap and `+N` focusable overflow popover listing hidden tags in group → colored → neutral vocabulary order.
- **Icon-only compact surfaces:** Tags with a built-in glyph (96 glyphs across 8 headings in a 320px keyboard-navigable icon picker) or uploaded static thumbnail render icon-only (`16px` beside list titles, `14px` on board cards and two-line navigators, `24px` hit target) with accessible name `"{Group}: {name}"` and hover/focus tooltip. Pickers, ticket property bars, Settings, filters, and conflict reviews always pair the icon with its text name. When the first group uses icons, reserve an aligned 24px slot between list reference and title.
- **Conflict review on scope/move:** Creating a group, moving a tag into a group, or expanding a group's collection scope previews overlapping assignments (including Trash and quarantine), requires an explicit per-item resolution before enabling Apply, refreshes if assignments changed during review, and offers Undo in the status line.

## Handoff roles

Desktop 73 is the design the app follows. It keeps the roles of the Desktop 70 handoff and changes their sizes, weights and spacing. The [role mapping](desktop-70-roles.csv) records all 400 handoff decisions, including aliases whose values depend on pane width or theme. An owner layout identifies the component or feature that adopts the measurement in its own slice. The token browser reads computed production CSS for active roles.

Keep one designated editor for changes to `styles.css` and the shared rules in `patterns.css` during parallel adoption. The individual density sheets belong to their named component owners. Keep `density.css` as the common import while existing and migrated controls coexist.
