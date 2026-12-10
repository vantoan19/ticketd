# Design foundations

Canonical hex, pixel, shadow, and spring definitions live in [`apps/desktop/src/styles.css`](../../apps/desktop/src/styles.css). This document defines semantic roles, usage boundaries, and visual invariants that the CSS file alone does not explain.

## Composition and approved deviations

- **Flat documents:** Do not wrap individual properties, empty states, or relationship sections in cards. Reserve elevated cards for decision cards, management summaries, Board cards, and floating overlays. Separate document sections with space and headings, never horizontal rules.
- **Quiet chrome:** Ticket status group headers are quiet 36px rows without bands or rules. Code blocks and recessed notices use `--recessed`. Canvas (`--background`) appears only outside the elevated content panel.
- **Approved deviations from the Vercel reference:**
  - Sidebar section labels (`Projects`, `Plans`, `Context`) are 12px secondary text in both themes.
  - Single-status views (e.g. `Ready` or a single-status filter) omit status group headers and render a one-line caption under the pane title.
  - Tag pills carry a shadow-boundary ring (`--shadow-border-base`) so they remain distinct in dark mode; links use `--link-foreground`.
  - Selected option tiles use a 2px edge rather than a fill change.
  - The unlinked project choice is always labeled **"No project"** (never "None" or "Unassigned").

## Color roles and themes

- **Surface hierarchy:** `--background` (canvas & navigation; `#151515` in dark, with `--stage-background` `#f1f1f2` / `#0c0c0c` for outer framing) → `--surface` (inset content panel, dialogs, sheets; `#1a1a1a` in dark) → `--recessed` / `--well-tray` (recessed trays and quiet wells; `#1c1c1c` with `--well-ring` / `--shadow-tray` in dark) → `--card` / `--sheet` (elevated cards and paper sheets; `#252525` with specular top rim via `--shadow-sheet` in dark) → `--popover` (menus, popovers, selects, command palette; `#2f2f2f` in dark so overlays never blend into panels). `--well` (`#f5f5f5` light, `#1e1e1e` dark) sinks below `--card` in light and rises between `--surface` and `--card` in dark; `--hairline`, `--spine`, and `--chip-well` provide calm internal dividers and quiet metadata wells. `--hover` marks hovered rows/cards; `--accent` marks selection and current navigation so hovered rows never look current.
- **Text hierarchy:** `--foreground` (`#171717` light, `#f5f5f5` dark — titles, prose, active values), `--muted-foreground` (`#4d4d4d` light, `#c6c6c6` dark — navigation, labels, timestamps, necessary small text — always ≥ 4.5:1), `--disabled-foreground` (`#6b6b6b` light, `#a3a3a3` dark — disabled labels and placeholders, readable without opacity dimming across every dark surface up to `--popover` `#2f2f2f`; never dim an entire panel with opacity). `--faint` is decorative only.
- **Semantic actions and Paper & Dot:** Primary actions invert `--foreground` / `--surface`. Destructive labels on neutral surfaces use `--destructive` (`#991b1b` light, `#ff7a7f` dark); error callouts pair `--error-surface` (`#fef2f2` light, `#36191b` dark) with `--error-foreground` (`#991b1b` light, `#ffd4d6` dark). Under **Paper & Dot**, controls stay calm neutral surfaces while semantic meaning lives in small `StatusDot`s (≤ 10px) and WCAG-safe 14px leading icons (`--icon-positive`: `#18794e` light / `#5ce09e` dark, `--icon-caution`: `#a15200` light / `#ffbe55` dark, `--destructive`, `--link-foreground`: `#005fcc` light / `#58b4ff` dark, `--violet`: `#7820bc` light / `#cf9eff` dark — all ≥ 4.5:1 on every card/surface/popover/recessed fill). Raw `--status-blocked` (`#FF990A`) is strictly for `StatusDot` fills, never text or standalone light-mode icons.
- **Automation canvas exception:** Step cards use colored 28px icon tiles to distinguish step kinds (`--interactive` trigger, `--foreground` Run agent, `--violet` If / Taken over, `--teal` Change ticket, `--pink` Notify me) and step run states, always paired with visible text labels.
- **Theme switching and startup:** Theme preference (`System` default, `Light`, `Dark`) applies at `:root` (`data-theme="dark"`) immediately without reload; `[data-theme-preview="light"|"dark"]` scopes preview subtrees using tokens (never `dark:` utilities inside previews). A blocking startup script applies the stored theme before modules load while the native window stays hidden until painted (with a 5s native watchdog fallback).

## Status, Plan progress, and Sync indicators

- **`StatusIcon`:** Custom 16-unit SVG family (16px rows/headers, 14px cards/chips, 12px min; never uses Lucide stroke): empty circle (`Todo`), right-half pie (`In progress`), three-quarter pie (`In review`), solid disc with surface check (`Done`), circle with slash (`Canceled`), circle with equals (`Duplicate`, always naming its canonical ticket). Moving states use `--foreground`, Todo/Done use `--muted-foreground`, Canceled/Duplicate use `--disabled-foreground`. Status changes sweep clockwise (`--dur-4`); Done fills and draws its check (`--dur-settle`, `--motion-swift`); initial mounts and history stay still.
- **Status dots (one meaning everywhere, never shown without words):**
  - **Green (`--status-ready`):** Ready, synced, open external source.
  - **Orange (`--status-blocked`):** Blocked, Needs you, Source unavailable, unrecognized tracker state, unresolved publication.
  - **Blue (`--status-unread`):** Unread item or unseen finished Chat.
  - **Teal (`--teal`):** Monitoring (Chat waiting on finite background tasks).
  - Transient or settled states (`Refreshing GitHub…`, `Closed on GitHub`) use words without a dot. Current PR check failures use a red cross + word; historical check failures use a neutral cross.
- **`PlanRing` and `PlanSplitBar` (`features/plans`):** Consume whole-Plan `PlanCounts` across non-trashed countable tickets (`Todo + In progress + In review + Done`; `Canceled` and `Duplicate` excluded). Announce `"<Plan>, <done> of <countable> done, <moving> moving"`.
- **Sync status indicator:** 6px corner dot prioritizes Needs attention (`--status-blocked`) → Offline (`--status-neutral`) → Syncing/pending uploads → Synced (`--status-ready`) → Setup (`--status-neutral`); arrows rotate whenever sync or refresh is active (still under reduced motion).

## Typography

- **Families and weights:** Local Geist Sans (real `400`, `500`, `600` faces — never synthesize `550`, `650`, or `700`) for UI and prose; Geist Mono for references, paths, commands, and code. Prose wraps with `text-wrap-style: pretty`; headings use `balance`.
- **Root and working roles:** Keep root `16px` for `rem` math; `body`, dialogs, sheets, popovers, and menus default to the `14px/20px` working role (`--text-ui`), never shrinking the workspace to a 13px root. Minimum text size is `12px` (`--text-caption`).
- **Reading scales:** Ticket titles use `25px/32px` (`--text-ticket-title`) and drop to `21px/28px` (`--text-ticket-title-compact`) in panes at 480px or narrower. Ticket descriptions use `15px/24px` (`--text-doc`). Review reports use `14.5px/23px` (`--text-ticket-report`). Long-form Document readers and expanded Chats use `16px/26px` (`--text-reading`) with `28px/36px` Document titles (`--text-doc-title`) and the `--text-reading-section*` / `--text-reading-subsection*` heading ladder. First run and expanded hero headers use `32px/40px` (`--text-section`). Management and dialog titles use `24px/32px` (`--text-title`).
- **Inline code:** Use regular Geist Mono 13/20 with the recessed fill and inset tray hairline. Each wrapped fragment keeps the same inset edge and corner radius in reading and rich editing.
- **Shortcuts in text:** Use boxless Geist Mono `ButtonKeyHint` (`12px`) inside buttons; reserve boxed `<Kbd>` chips for tooltips, standalone shortcut tables, and palette/capture footers.

## Spacing, sizing, icons, and tooltips

- **Control heights:** Small `32px` (all buttons, including dialog primaries, and pickers), Default `40px` (search and form inputs), Large `48px` (prominent actions), Header controls `28px` (`--header-control-height`) inside `48px` pane headers.
- **Coarse pointers:** Expand interactive targets (buttons, chips, inputs, board card metadata rows, Chat row More) to a real `44px` minimum without overlapping neighbors or altering fine-pointer geometry. Switches keep their 36px × 20px track inside the 44px hit box.
- **Icons:** Lucide icons use `--icon-stroke: 1.75` globally: `16px` inside ordinary controls and icon-only header buttons, `14px` inside `compact` (28px) and `sm` (32px) buttons. Icon-only buttons require accessible names and tooltips.
- **Radii:** Map every radius to a token following the concentric rhythm (`--radius-tray` 14px → 4px bezel → `--radius-sheet` 10px → 4px mat → `--radius` 6px controls), alongside `--radius-segment` 4px inner segments/keys, `--radius-card` 8px cards/rows/code, `--radius-panel` 12px panels/menus/dialogs/sheets, and `--radius-pill` 9999px tags/badges only.
- **Tooltip contract:** One dark chip in both themes (`--tooltip` / `--tooltip-foreground`, 12/16, max 240px wrapping, no arrow, `--shadow-tooltip`), backed by one app-level provider (`400ms` initial delay, `300ms` warm-skip window). Opens on hover or keyboard focus only (never on focus returned by a closing overlay), closes when a menu/dialog opens, and is non-hoverable so adjacent icons stay reachable. Never mount empty tooltips, never use native DOM `title` attributes (banned by lint), and never place essential explanation exclusively inside a tooltip.

## Shadows, overlays, and focus

- **Shadow-based boundaries:** Use shadow rings (`--shadow-border-base`, `--shadow-panel`, `--shadow-card`, `--shadow-card-lift`, `--shadow-tray`, `--shadow-sheet`, `--shadow-sheet-hover`, `--shadow-paper-button`, `--shadow-menu`, `--shadow-large`, `--shadow-modal`) instead of stacking CSS borders with matching shadows. Every portaled overlay must declare an explicit opaque background and foreground (`--popover` or `--surface`), and no stylesheet may strip an overlay's shadow.
- **Quiet overlay scrollbars (`.q-scroll`):** Opt scrolling panes into `.q-scroll` so the thumb stays transparent at rest (`--scrollbar-thumb-idle`) and reveals only on container hover, `.is-scrolling` (`--scrollbar-thumb-hover`), or direct thumb hover (`--scrollbar-thumb-active`). Implement `.q-scroll` using `::-webkit-scrollbar*` rules only — never set `scrollbar-width` or `scrollbar-color`, which turn custom WebKit scrollbars off in Chromium.
- **Outline-only focus:** Draw keyboard focus exclusively with `outline` (`2px solid var(--ring)` at `2px` offset on free-standing controls, `-2px` offset inside scrolling lists/rows, `1px solid var(--input-focus)` on text fields) — never `box-shadow`, so focus never collides with borders or elevation. Pointer modality reset clears `outline` only, programmatic focus on containers/headings shows no ring, and forced-colors mode preserves system-visible outlines. Guard tests enforce these rules.

## Tag appearance, groups, and icons

- **Shared vocabulary and looks:** Every tag starts `Neutral` and may choose `Red`, `Orange`, `Yellow`, `Green`, `Teal`, or `Purple` (≥ 4.5:1 text, ≥ 3:1 meaningful outlines in both themes) plus an optional one-line description. Each tag group (and `Other tags`) picks one look: `Dot`, `Outline`, `Tint` (default for new groups), or `Solid` (`Other tags` defaults to `Dot`).
- **Pill geometry:** 20px high (`2px 7px` padding) on list rows and board cards; 22px high (`3px 8px`) in ticket properties; 16px caption with 4px marker gap and `+N` focusable overflow popover listing hidden tags in group → colored → neutral vocabulary order.
- **Icon-only compact surfaces:** Tags with a built-in glyph (96 glyphs across 8 headings in a 320px keyboard-navigable icon picker) or uploaded static thumbnail render icon-only (`16px` beside list titles, `14px` on board cards and two-line navigators, `24px` hit target) with accessible name `"{Group}: {name}"` and hover/focus tooltip. Pickers, ticket property bars, Settings, filters, and conflict reviews always pair the icon with its text name. When the first group uses icons, reserve an aligned 24px slot between list reference and title.
- **Conflict review on scope/move:** Creating a group, moving a tag into a group, or expanding a group's collection scope previews overlapping assignments (including Trash and quarantine), requires an explicit per-item resolution before enabling Apply, refreshes if assignments changed during review, and offers Undo in the status line.
