# Project Instructions settings design draft

Project Instructions let a Project select a Workflow guide and add to or replace Workspace instructions for specific work. The settings should show which guidance applies before someone opens an editor.

## Find a Project

In **Settings › AI › Instructions**, put **By Project** beside the page title. The shortcut scrolls to the Project list and focuses its heading. Opening a row drills in under the existing Instructions section. Back and Escape return focus to that Project's row. If the row has gone away, focus the **By Project** heading.

On the **Projects** page, expanding a Project shows its checkouts and its Instructions. Use the same two sections in both entry points.

```text
Project Instructions
├── Workflow guide
│   ├── Effective guide and its source
│   └── Open · Change
└── Topic instructions
    ├── Topic name and effective state · Edit / Add / Restore
    └── Preview across the row
```

## Workflow guide

Show the effective guide name and source. **Uses Workspace default** covers the inherited guide or the Workspace's absence of a guide. **Selected for this Project** identifies a saved choice. **Off for this Project** explains an explicit choice to send no guide. The guide goes with the first message of a new Chat. Opening a saved guide opens the shared Workspace guide.

**Change** opens the shared radio menu. Place **Use Workspace default** first and show the effective Workspace choice under it. Follow with the saved guides and finish with **No guide** after a divider. Use the shared menu icons and trailing selection check. Give the menu enough width for the default choice and let longer names wrap or truncate within the available overlay area.

When the selected guide is in Trash, show its name and **Restore** in the transparent Settings list footer. Restore returns the guide to the picker. Undo from the Trash action also restores the Project's selection.

## Topic instructions

Keep Tickets, Updates, Documents, Files, Evidence, and Plans in that order in each Project. Show the effective state beside the topic name. The row has one main action at the trailing edge.

| State              | What the row shows                                      | Row action |
| ------------------ | ------------------------------------------------------- | ---------- |
| Adds to Workspace  | The mode picker and the Project preview                 | Edit       |
| Replaces Workspace | The mode picker and the Project preview                 | Edit       |
| Uses Workspace     | The state and a Workspace preview when one is available | Add        |
| No instructions    | The empty state                                         | Add        |
| In Trash           | Trash state and whether Workspace instructions apply    | Restore    |

The mode uses the shared compact caption button and radio menu. A mode change applies in place. **Edit** and **Add** open Capture for the Project's Markdown. Show **No text yet** when a saved topic has an empty preview.

Archived Projects show their saved guide, topics, and effective modes for inspection. Offer **Open** for saved instructions, with a Settings list footer summarizing topics without Project instructions. Reactivate stays in the Project header.

## Narrow panes and shared controls

The topic name and state may wrap together within the available pane width. Give previews the full row width and keep the main action reachable. Guide controls move below the guide details when space is limited. Use the shared sections, list, menu, Capture, and hairline footer styles from the desktop design system. [Design system and shared components](../../DESIGN.md#11-design-system-and-shared-components)

## Review decision

Prefer a fixed topic order so each topic stays in a familiar position as overrides are added. A grouped layout brings overrides together and moves a topic when it gains a Project instruction.

Check Settings and expanded Projects in Light and Dark at 390, 480, and 1280 px. Exercise the shortcut, focus return, guide selection, mode changes, Edit, Add, and Trash with Restore and Undo. Open an archived Project to verify the read-only actions.
