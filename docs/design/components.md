# Shared components and interaction contracts

Shared primitives and slot compositions live in [`apps/desktop/src/components/ui/`](../../apps/desktop/src/components/ui/) (Levels 1–2); ticketd-aware recipes live in [`apps/desktop/src/features/`](../../apps/desktop/src/features/) (Level 3).

## Rules that keep the system small

- **Check the catalog first:** Extend an existing component with a named variant or size before creating a near-duplicate; never give two components the same name.
- **Earn promotion:** Build new UI inside the feature that needs it; promote to Level 3 on a second real use with the same meaning, and into `components/ui/` only when it carries zero ticketd domain words.
- **Variants vs. separate components:** Add a variant when anatomy and behavior stay identical and only function/tone differs; otherwise create a dedicated component or recipe.
- **Narrow APIs:** Pass content via `children` or named slots; restrict props to design-decided enums (`variant`, `size`, leading icon).
- **Radix and token discipline:** Copy Radix-backed shadcn/ui primitives and restyle solely with semantic tokens. Keep feature stylesheets to layout (`position`, `size`, `spacing`, `grid`); shared visual roles live in `components/ui/surface-roles`. Never use `!important` to override shared controls.

## Shared component catalog

On Agent and discussion screens, buttons use `size="control"` (28px high, 16px icon) and icon buttons `size="icon-control"`; a secondary action standing on the page uses `variant="edge"` (a hairline edge, no fill). Use `Button variant="paper"` for a secondary action on a recessed tray or in a quiet notice. Its raised neutral fill uses the shared paper boundary. Section text and icon actions use the `quiet` and `icon-quiet` sizes at 26px, with 44px targets on coarse pointers.

- **Inline indicators & identity:** `Badge` (`tag`, `source`, `doc`, `record`, `filter`), `FilterChip`, `Reference` (Geist with tabular figures), `Count` (13/18 tabular with crossfade), `Progress` (64px named bar, forced-colors safe), `StatusDot` (6px; amber only for `attention`, red for blocked and failed) + `StatusLabel`, `Spinner` (every turning icon; it turns the box, since a turning SVG redraws the whole window), `RecordLink` (`1px --interactive` underline; unresolvable references stay plain mono; `[[T-KQ8]]` renders without brackets), `Time` (focusable `<time>` with exact-time tooltip; formatting owned by `lib/format.ts`).
- **Buttons, keys, & inputs:** `Button`, `ButtonKeyHint` (boxless inline 12px mono), `IconButton`, `CopyButton` (2s check + `"Copied"` tooltip), `Kbd` (`inverted` in tooltips; boxed in docs/footers), `KeyChords` (platform glyphs from `lib/shortcuts.ts`), `Input` (including `inline` in-place title/purpose edit), `SearchInput` (fixed width, inner icon, custom clear button), `Switch`, `SegmentedControl` (equal-width grid by default, 26px content-sized `section` variant for short section controls, gliding thumb in both), `ChoiceTiles` (Radix RadioGroup of 2–3 column tiles or 64px hairline rows).
- **Structure & headers:** `PaneHeader` (48px non-wrapping header with `16px` leading / `12px` trailing inset, a 14/20 medium title and a bottom line, collapsing `PaneHeaderButton`s below `420px`, inline Search expansion, and `ReturnCrumb` slot), `PageHeader` & `ManagementPage` (960px column on 24px gutter), `SectionHeader` (heading + count + actions), `Card` & `CardFooter`, `Item` (36px section row), `IconTile` (40px recessed tile + 20px icon), `Steps` (numbered timeline or `settings` radius-12 list), `CommandBlock` (unselectable `$` prompt, `--syntax-keyword` placeholders, Copy).
- **Lists and paging:** Use `GroupHeader` and `PagedGroupBody` for grouped results. The TicketList and Inbox use inset dividers. Show an open record with a neutral fill, keyboard focus with an outline and bulk selection with the checkbox. `Pager` keeps its accessible name and focus while another page loads.
- **Timelines and disclosures:** Use `Timeline`, `CommentRow` and `EventRow` for connected Activity and external conversations. Keep author identity visible and leave a link at the original position of the latest report when its full text appears above. `Time` gives the exact local time on focus. Use `Disclosure` for one level of disclosure, `Clamp` for long reports and `PathText` for elided paths. Use `Skeleton` with the shared 300ms delay and `FileCard`, `FileGrid` or `ViewBar` for attachments.
- **Feedback & overlays:** `Alert` (`neutral`, `attention`, `error`; `compact` single row), `EmptyState` (`block` top-anchored 48px down, `inline`, `hint`; copy from `lib/empty-copy.ts`), `StatusLine` (one transient 40px pane-bottom bar), `FloatingPromptCard` (persistent bottom-right update card), `OverlayBoundary` (constrains menus/popovers inside the panel or pane), `ConfirmPopover` (300px `role="alertdialog"` anchored confirmation), `ChoiceList`, `Picker`, `TagPicker`, `TicketPicker`, `RecordPicker`, `DialogShell`, `DialogContent` (`viewer` only).

## Control and state recipes

| State          | Contract                                                                                   |
| -------------- | ------------------------------------------------------------------------------------------ |
| Rest           | Clear label, semantic surface/foreground, stable geometry                                  |
| Hover          | Subtle neutral fill/border change; zero scale or translation                               |
| Keyboard focus | Outline-only ring independent of hover and selection                                       |
| Pressed / open | `--accent` fill with semantic `aria-expanded` / `aria-pressed`                             |
| Disabled       | Native disabled semantics, readable `--disabled-foreground` (no opacity fade), explain why |
| Pending        | Preserve button width, show progress text/icon, prevent duplicate submit, retain draft     |
| Invalid        | `FieldError` + `aria-invalid`; never rely on red outline alone                             |
| Failure        | Actionable local error with Retry where viable; never fake saved state                     |
| Success        | Updated value and quiet confirmation; never toast autosaves                                |

- **Forms & layering:** Always provide persistent labels (placeholders are examples only) and align full-width inputs with trailing actions. Never mix unstyled native `<select>` elements with themed controls. Escape dismisses only the frontmost overlay without discarding drafts: caret-anchored slash/insert popovers consume Escape inside editors; Failure Details consumes Escape before its parent status line or dialog; one action never spawns stacked overlapping editors.

## Paper & Dot and Edge-to-Edge Hairline footers

All popovers, dialogs, sheets, floating prompts, and actionable/summary cards share one placement grammar:

- **Paper & Dot:** Neutral surfaces (`default`, `outline`, `paper`, `ghost`, `destructive`) with semantic meaning carried solely by `StatusDot` and `14px` colored icons (`--icon-positive`, `--icon-caution`, `--destructive`, `--link-foreground`). Pure dismissals (`Cancel`, `Close`, `Not now`, `Later`) are text-only.
- **Edge-to-Edge Hairline footer (F2):** Full-bleed `inset 0 1px 0 var(--group-hairline)` over a transparent footer strip (`CardFooter`, `PopoverFooter`, `DialogShell`, floating prompts, editor sheets): `10px 16px` padding on compact surfaces, `11px 20px` on wide cards/dialogs/sheets.
- **Universal Bottom-Right Primary placement matrix:** Quiet utilities, escapes, links, switches, status notes, and isolated destructive escapes anchor **bottom-left (`leading`)**; secondary and single primary commit actions anchor **bottom-right (`trailing`)**:

| Action count   | Narrow popover / floating prompt (≤ 340px)                              | Wide actionable card / notice                                         | Modal dialog / editor sheet                                   |
| -------------- | ----------------------------------------------------------------------- | --------------------------------------------------------------------- | ------------------------------------------------------------- |
| **1 action**   | Optional link left · Primary right (`×` top-right if dismissible)       | Optional link left · Primary right                                    | Optional note/switch left · Primary right                     |
| **2 actions**  | `[Cancel / Secondary] [Primary]` right (or escape left · Primary right) | Escape/utility left · Primary right, or `[Secondary] [Primary]` right | `[Cancel] [Primary]` right                                    |
| **3 actions**  | Compact icon utilities left · Primary right (never 3 full text buttons) | Utility / `Deny` left · `[Secondary] [Primary]` right                 | Utility / switch / `Delete` left · `[Cancel] [Primary]` right |
| **4+ actions** | Vertical action list (`DropdownMenu` / `ChoiceList`)                    | Max 3–4 visible (`1` utility left + `2–3` right) or fold into `⋯`     | In-body `ChoiceList` / `ChoiceTiles` + single footer commit   |

## Menus, selects, popovers, and pickers

- **Placement and surface:** Open `4px` below the trigger (flipping above on collision, `16px` clearance, contained within `OverlayBoundary`) on `--popover` with `--radius-panel` and `--shadow-menu` (`--shadow-large` for form popovers). Anchored popovers and dropdowns shrink to fit the available pane width. Menus are typically `220–280px` and pickers `280–320px`. Scrollable lists cap at `320px` height.
- **Rows and hierarchy:** Property choices in `ChoiceList` and `Select` start at `28px`. Use `size="tall"` for `36px` ticket and record choices. Standard dropdown and context-menu rows use the `28px` control height and grow to at least `44px` for coarse pointers. Put the `14px` icon before the label and a keyboard shortcut or `14px` check at the end. Keep the check visible independently of the keyboard highlight. The All tabs menu is the exception: it fills the current row and draws no check, and `aria-checked` carries the state. Divide groups with `--group-hairline`. Give unavailable rows a reason aligned with the label. Use `SelectTrigger size="compact"` for a `28px` trigger beside a label and `Picker stacked` for a labeled form field.
- **Compact work lists:** Use `CompactPopoverContent` for active work beside a status trigger. It fits the available pane, scrolls at 320px, and uses single-line 30px rows. Use quiet group labels and fold finished work with `Disclosure`. Use a sibling `IconButton` for Stop so it has its own focus and action. The [Report Exports List story](http://127.0.0.1:6006/?path=/story/components-overlays-compactpopover--report-exports-list) shows an independently stoppable report export and a long finished group.
- **Choice semantics:** Single-choice pickers highlight and check the current value on open (clear choice such as `"No project"` sits last after a separator). Multi-choice tag pickers stay open while toggling. Never build a one-item menu or a popover that is just a stack of buttons; destination-only popover footers use full-width `36px` `PopoverFooterRow` items (chevron for in-app, `↗` for external).
- **Searchable pickers:** Keep the compact `28px` search field inset above the scrolling list. Leave the query visible when there are no matches and offer `Create “x”` when new values are allowed. Escape returns focus to the trigger. `TicketPicker` checks exact reference first (`150ms` debounce) and shows six `36px` rows (three in compact Link dialog). `RecordPicker` groups linked records, recent records and search results across tickets, Documents, Plans and Projects.

## Right-click menus (ContextMenu)

Right-click opens the menu of the record under the pointer, built from the same rows as its `⋯` DropdownMenu (`useMenuParts`), so the two cannot drift. Records opt in with `ContextMenuTarget`; surface, rows, highlight, hairlines, disabled reasons, and destructive rows are the dropdown's, with these differences.

- **Resolution order (first match wins):** an isolated HTML/ZIP preview keeps its own menu → editable text keeps the system menu → Shift+right-click in a development build gives the WebView menu (Inspect) → selected read-only text gives the selection menu → a record gives its menu → empty space and window chrome give nothing (no Reload, Back, or Inspect).
- **Grid and size:** one column grid `[14px icon] 8 [label] [key or value] 8 [14px chevron or check]` on every level, keeping the last column when any row has a chevron or check. `256px` wide; height follows the window with `16px` clearance and scrolls inside (no `320px` cap; dropdowns keep it).
- **Order and words:** Open · Change · Act · Copy · Danger, hairlines between groups; a group of one sits only at the top or bottom. One label and icon per verb across records (Open in graph, Show in Finder, Copy, Trash2); `…` only when a dialog or picker opens first; toggles swap their label (Follow/Unfollow). A Plan reads `Rename` (it edits in place). A web link's menu is one group (Open link `↵`, Copy link address); a ticket chip's opens Open, Open beside, then Copy reference and Copy Markdown link.
- **Right column:** a mono key only where pressing it on the focused record does the same thing (`S`, `P`, `L`, `T`, `H`, `E`, `⌘⇧C`, `↵`, a graph canvas's `+` and `−`); a value in sans (a time, `2 of 3`).
- **Placement:** at the pointer, flipping left or up near an edge, and moving in until it fits a narrow window. Shift+F10 or the ContextMenu key opens it under the focused record with the first row ready; when it does not fit below it opens above, its bottom edge on the row's top, and when it fits neither way it takes the side with more room and scrolls. Below `560px` a submenu replaces its menu under a back row, with the current choice focused and highlighted.
- **Context Ring:** while a record's menu is open, `data-ctx-target` draws a `1px --ring` outline over `--ctx-target`; never on the open ticket or checked rows. Nothing else moves, and it clears on close (`body[data-ctx-open]` meanwhile).
- **Smart Bulk:** on a checked row the menu acts on the checked set (`N tickets selected`, `2 of 3`, `Move 3 tickets to Trash`); on an unchecked row it acts on that row and the checks stay.
- **Selection menu:** Copy, Copy as Markdown quote · Add to chat (when selected inside a quotable source), Create ticket from selection…. The selection stays painted (CSS Custom Highlight `ctx-selection`, since WebKit drops it when the menu takes focus) and is restored on Escape. The new ticket's description ends `From T-UB566`, or `From T-UB566 · Update by codex, 16 h ago` for an update, leaving the person's own update unnamed (`· Update, 16 h ago`). The Add to chat bar steps aside while any menu is open.
- **Coverage:** ticket rows, Board cards and columns (`Fold {status}` on every column), Plan Overview rail ticket rows (single-ticket menu, no Smart Bulk) and linked Document cards (Open `↵` · Set as spec or Stop using as spec, Copy Markdown link · Remove from Plan; an archived Plan keeps Open `↵` and Copy Markdown link), Plan Evidence PR links, Documents, Files, Chats (rows, responses, code blocks, `#706` rail changed files, folder, and linked records with Remove Undo, sub-agents with `Open {T-XXXX} beside Chat`, queued `Send now`/`Steer now` messages, file tabs & inspector file pills), Inbox entries, Sidebar nav items, Ticket detail nested items (updates, evidence, attachments/Docs, blockers/subtickets), Projects (sidebar & page), Automations/Runs (`Open run`, `Copy run ID`)/steps, and Graph nodes/canvases.
- **Feedback and keys:** Reversible actions act at once with Undo in the pane `StatusLine`. Irreversible ones confirm in an anchored ConfirmPopover with Cancel focused. Single-key shortcuts pause while a menu is open. Escape closes a child submenu and returns focus to its opener. A second Escape dismisses the parent.

## Dialogs and confirmations

- **Sizes and variants (`DialogShell`):** `sm` `480px` (confirms), `md` `640px` (forms/pickers), `lg` `920px` (review/compare); New ticket is `640px`, expands to `880px` and stands in the middle of the window; Capture is `560px` non-modal or `760px` modal over `--scrim-soft`, `96px` from the top; attachment/diagram previews use `DialogContent` size `viewer` (no footer). Multi-step flows keep one size and swap body content; tabs sit in the `tabs` slot under the header without jumping dialog height.
- **Position, lifecycle, and focus:** Anchor at `max(48px, 12vh)` and grow downward (body scrolls internally; header/footer stay fixed; never re-center while typing or expanding). New ticket, the command palette and short Agent dialogs (`variant="centered"`) are centered instead. Closing surfaces stay inert in Radix Presence until `onExitComplete` finishes before releasing form state or media. Focus opens on the first input (or `Cancel` for destructive confirms / `ConfirmPopover`) and returns to the live opener (or its responsive equivalent) unless the user already moved focus elsewhere.
- **Search:** Use the same palette variant in the app and catalog. Center it horizontally with a stable top inset that shrinks in short windows and scroll only the results.
- **Failure in dialogs:** Keep the dialog open and display a compact error `Alert` above the hairline footer; keep primary button labels stable and place counts/blockers in the footer note slot.

## Recorded lint debt

Pre-existing violations live in `apps/desktop/eslint-suppressions.json` (and raw CSS counts in `apps/desktop/src/test/design-tokens.test.ts`). Both may only shrink — prune entries in the same change (`npx eslint --prune-suppressions` inside `apps/desktop`). Remaining suppression categories:

- **Feature `no-restyle` classes on shared components:** Replace with named variants/sizes on the shared component rather than hiding classes on wrappers.
- **Composite overrides inside `components/ui`:** Promote spacing/type/color overrides to explicit variants on the wrapped primitive.
- **Unscaled arbitrary values:** Keep until a deliberate token or utility is approved.
- **Toggled ghost-button fill (`Activity.tsx`):** Needs a shared pressed ghost-button treatment before removing.
