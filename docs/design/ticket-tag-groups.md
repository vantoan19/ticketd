# Ticket tag groups

## Workspace setup

Settings › Workspace › Tags owns the workspace vocabulary. An empty workspace offers **New group** and uses Type with bug and design as an example. Type is a name people choose. Tickets, Documents, and Files share the vocabulary. A group applies to the selected collections, and each item in scope can have zero or one value. Tags remain independent elsewhere. Existing groups and newly created groups start with Tickets in scope.

New group takes a unique name and existing or new tags. Show how many distinct tickets will gain a value. Add tag on a group accepts a new name or an existing tag. A tag can belong to one group. Both New group and Add tag preview assignment conflicts before saving. A group menu offers Rename, Edit scope, Move up, Move down, Look and Remove group. Dragging and the move commands set the same workspace order. Moving a tag to Other tags preserves its assignments.

Removing a group immediately returns all its tags to Other tags. Keep their names, icons, colours and assignments. The status line confirms the removal and offers Undo. A failed settings read offers Retry. Show the empty state only after a successful read. In a read-only workspace, keep settings visible and explain why editing is disabled.

### Scope and usage

Show the applicable collections beside the group name. A tag row has a count for
each collection in fixed columns. At narrow widths the counts wrap below the
tag name while the actions stay at the end of the row.

Edit scope uses one dialog. The Applies to checkboxes can select any collection.
When an item has multiple values in a collection being added, show its title,
collection, and competing values. Require an explicit choice per item. If an
assignment changes during the review, refresh the preview and clear the choices.
Keep the Apply scope and Cancel controls visible while a long review scrolls.

Applying the change saves the scope and reviewed choices together. Removing a
collection keeps the current tag assignments. The status line offers Undo and
names the affected item if a later edit makes the restore unsafe.

## Tag appearance

Every tag starts Neutral and keeps its colour when moved. The editor offers Neutral, Red, Orange, Yellow, Green, Teal and Purple, with named keyboard-selectable swatches and an optional one-line description. Use the theme-specific tag colours on named pills and compact glyphs. Group membership and status are readable without colour.

Choose one look per group. Other tags share a look too. A new group starts with Tint and Other tags starts with Dot. A neutral tag uses the ordinary quiet pill. On coloured tags, Dot adds a small dot, Outline adds a coloured border and dot, Tint adds a pale fill and dot, and Solid uses a coloured fill with legible text. Check text at 4.5:1 in both themes and meaningful outlines at 3:1 against adjacent surfaces. A grouped pill exposes its group and value to assistive technology and offers its description on hover or focus.

Named tags on list rows and status-board cards are 20 px high, with 7 px of horizontal and 2 px of vertical padding around a 16 px caption line. In ticket properties, allow 8 px horizontally and 3 px vertically for a 22 px pill. The two-line navigator keeps 8 px side insets within its 16 px caption. Keep a 4 px gap between a dot or glyph and its name. Carbon and Primer both set distinct sizes for dense and regular labels. [Carbon tag dimensions](https://www.carbondesignsystem.com/building-blocks/core/components/tag/specifications) · [Primer label styles](https://github.com/primer/react/blob/main/packages/react/src/Label/Label.module.css)

### Tag icons

On list rows, in the two-line ticket navigator and on status-board cards, every tag with an assigned icon shows only its icon. Draw the icon at 16 px beside a list title and 14 px beside a board reference or in the two-line navigator. Use the desktop icon stroke for built-in glyphs and keep uploaded artwork in its original colours. Keep the 24 px target on rows and cards. On a card, extend the hit area beyond the reference line so assigning an icon does not shift the title down. When the first group has icons, reserve an aligned 24 px slot between the list reference and title. Show its assigned icon once, and leave the slot empty on a ticket without one. The first group sits beside the reference on a board card. Other icons and named tags use the existing metadata lane. Keep tags without icons as named pills in the group’s look. Two tags may use the same icon and both stay compact.

Built-in glyphs use the tag colour. An uploaded image keeps its artwork, aspect ratio and transparency. Hover, keyboard focus or tap reveals the tag name, group and optional description. Escape dismisses the tooltip. Use an accessible name such as “Type: bug”. In the picker, ticket property bar and Settings, pair the icon with its name. Filters, move previews and overflow continue to identify values by name.

Workspace › Tags uses the shared Settings page column, section headings and grouped lists. Give each tag a standard settings row with its icon tile, name, optional description, usage counts by collection and detail chevron. Put New group in the page bar and Add tag in each group’s section heading. Opening a tag uses the same detail navigation as Agents and Ticket sources on desktop and narrow screens. The page header shows the tag’s artwork, name and group. An Appearance section holds the Icon, Color and Description rows. Back or Escape returns focus to the tag in the list. The Icon row is one outline button that shows the current icon at 16 px in the tag colour, its name and a chevron; its accessible name is “Icon: Beetle”. It reads **No icon** with a ⊘ mark, **Uploaded image** with the image, and for a glyph name this version cannot draw, the plain Tag glyph and the name in words (“Satellite dish”) with nothing checked in the grid. The button opens the icon picker, described below. While a choice saves the button is busy rather than disabled, so it keeps its width and focus; in a read-only workspace it is disabled under the page’s existing explanation. **Upload image…** chooses a PNG, JPEG, WebP, GIF or SVG file and shows the uploaded image on the button, in the tag row and in the header tile. **Replace image…** opens the file chooser again. **No icon** clears the assignment and brings back the named pill on rows and cards. Cancelling a selection or choosing an unreadable image preserves the current icon. A failed import shows an inline error.

Store the artwork with the workspace tag so people can see it without access to the original file. Use a static thumbnail, centred within a square and scaled to fit; animated files contribute a still image. Changing an icon triggers a fresh overflow measurement and leaves ticket assignments and filters intact. The CLI continues to identify tags by name.

Linear’s project, team and view icons can use uploaded custom emoji. Ticketd applies that vocabulary to workspace tags and uses a bare symbol in its existing list and card layouts. [Linear’s emoji icons](https://linear.app/changelog/2022-04-28-search#emoji-icons)

### Icon picker

A 320 px popover aligned to the Icon button’s trailing edge, built from the shared Popover, Command, PopoverFooter and Tooltip. Search sits on top and takes focus. Below it are the 96 built-in glyphs under eight headings (Work type, Priority & status, Engineering, Design & content, Platforms & devices, People & communication, Planning & time, Objects & misc), twelve to a heading, in nine 32 px cells to a row with 2 px gaps. A heading stays at the top of the list while its glyphs scroll. The grid is neutral, a fixed 320 px high (less in a short window) so typing never moves the footer. The tag’s own glyph carries the recessed fill and inset ring and is scrolled into view on open. Hovering a glyph shows its name in a tooltip. Under a hairline, two rows never scroll away: **No icon** (with a trailing check when the tag has none) and **Upload image…**, which reads **Replace image…** once there is an image.

Search ignores case and matches each glyph’s label, keywords and stored name (so “pen_tool” finds Pen nib), so “priority” finds Flag, Chevrons up, Equals sign and Chevrons down. A heading with no match hides. The first match is highlighted, so Enter picks it. With no match the list says “No icons match “zebra”” and Upload image… stays in the footer.

Tab stays inside the picker: Search, No icon, Upload image…, then back to Search. In Search, ← and → move the highlight one glyph and ↑ and ↓ move to the glyph above or below as drawn, across headings; Home and End jump to the first and last glyph. Arrows only move the highlight. Enter picks the highlighted glyph, saves it at once and closes the picker, replacing an uploaded image. Escape closes only the picker, so a second Escape goes back to Tags; focus returns to the Icon button after a pick, Escape or Upload image…, and Upload image… then opens the file chooser. Choosing the glyph the tag already has changes nothing. A failed save shows in the Icon row’s description and keeps the previous icon.

## List and status board

Show whole icons and named pills in a left-aligned row, first by group order, then coloured ordinary tags, then neutral ordinary tags, in vocabulary order within each set. Reserve room for a focusable `+N` when pills overflow. Hover, focus or activate it to reveal all hidden names in the same order. Anchor the overflow popup above the count, aligned to its trailing edge when space permits. Each hidden tag gets one compact row with its full name and assigned icon, or a colour dot when it has no icon. Use a hollow dot for Neutral. Highlight the count while the popup is open. Escape dismisses the disclosure and keeps keyboard focus on the count. Opening it keeps the row or card in place.

On a card, reserve the position beside the reference for the first group's value. Leave that position empty for an untyped ticket. Use the leading status icon to open the status menu. Pair an agent mark with its state below the title. Other groups and ordinary tags share a softly shaded card footer with the project or plan. Keep the context on the left and tags on the right when both are present. Status determines the board columns. Between 620 and 999 px of list width, reserve a compact metadata lane only when the first group has a value without an icon. Below 620 px the single-line ledger hides that lane and retains the type icon next to the title. In the two-line ticket navigator, put the value after the reference and truncate the update summary first.

## Picking and filtering

The ticket property, Edit tags command and New ticket draft use the same picker. Align each tag name after its assigned icon or colour dot, using a hollow dot for Neutral. A short dash marks the empty choice, and the trailing check identifies the current selection. Each group has a labelled, single-choice section ending with its empty choice, such as **No type**. Ordinary tags are independent checkboxes. Selecting design on a ticket with bug replaces bug in one action. Selecting the current value keeps it. No type clears just that group. Preserve other groups and ordinary tags in all three cases. On a saved ticket, announce the change and offer Undo. A draft saves its choices on Create. Applying a grouped tag through the CLI follows the same replacement rule.

List and Board share filter state. Give each group a submenu of checkboxes including No type. Match any checked value within a group, and require every active dimension to match. Ordinary tags retain their all-selected rule. Selecting bug and design shows “Type · bug or design”. Adding No type also includes unclassified tickets. Clearing all three removes the dimension. Apply staged checks on menu close and count the group once. Existing saved filters for an individual tag continue matching it by identity after a move.

In the list bulk bar, Tags › Type › design sets the group once across the selection. Keep other classifications and record each replacement in ticket history. A No type filter then excludes the newly classified tickets.

## Moving an assigned tag

1. From bug in Other tags, choose Move to › Type. Count distinct affected tickets. If all can keep bug without losing a value, apply the move and offer Undo.
2. When assignments overlap, show each affected ticket's reference, title and competing values. For example, “3 tickets already have another type” and “The other 49 tickets with bug just move.” Nothing is selected initially. Offer **Keep bug** and **Keep current type** for all conflicts, with individual overrides. When creating a group from several tags, offer every conflicting value that ticket actually has.
3. Enable **Move bug** after each conflict has one chosen value. Cancel discards the preview. Apply membership and assignment changes together. If assignments changed during review, refresh the affected choices before applying. Keep unrelated tags intact.
4. Report “Moved bug to Type and changed 3 tickets” and offer Undo. History identifies each replaced value. Undo restores group membership and the affected assignments together. If a later edit makes reversal unsafe, explain which assignment needs review.

Concurrent synced choices for one group use the existing field-conflict interaction. Keep the local value visible and offer the competing value for review. Grouping board columns by a tag group is a follow-up.
