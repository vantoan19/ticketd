# ticketd Design System

Use the Node version in `.nvmrc` and npm version from the root `package.json`.
Run `npm ci` once from the repository root, then start the local catalog with
`npm run design-system`. Open [Overview](http://127.0.0.1:6006/?path=/docs/overview--docs).
The preview imports desktop components and tokens from your checkout. It needs
no running desktop, personal Workspace, credentials or external service.

Use the toolbar to change theme and viewport. In Components → Button → Primary,
try a label or variant in Controls. The Docs tab links to the production source
on the main branch. To inspect local edits, open
[button.tsx](../desktop/src/components/ui/button.tsx) in this checkout.

Run `npm test --workspace @ticketd/design-system` for the story and component
checks. Run `npm run build:design-system` to build the local site in
`apps/design-system/dist`. The build writes its checkout commit to
`dist/revision.txt`. Local uncommitted edits appear in the build but have no
commit of their own. Neither the desktop build nor the public docs publish it.

## Component inventory and affected checks

From a clean checkout with dependencies installed, run:

```sh
npm run coverage --workspace @ticketd/design-system
node --test scripts/catalog-inventory.test.mjs
```

The audit rebuilds the Storybook index and writes `target/catalog-coverage.json`
and `target/component-inventory.json`. The inventory records the commit, whether
the input paths have local edits, six levels of production source, current owner
decisions, and the Desktop 70 handoff mappings. Open `sharedFamilies` and search
for `desktop-icon`, `paper-wait`, or `choice-list` to find public imports, approved
examples, and checks. Find layouts and product and screen modules under
`components`, with their source paths indexed by level. `comparison` records the
historical totals alongside the current counts.

Search the inventory by an exported name or a phrase in `responsibility`, such
as `exact reference`, `Ticket status`, `Settings rows`, `provider mark`,
`attached File`, `tag group draft`, or `saved Document`. The corresponding
entries give the preferred import, states, when to choose a different component,
and two production uses where available. SettingsList is indexed as a layout.
Open an `example.id` as `?path=/story/<id>` in the catalog. If `example` is empty,
read `gaps` and follow the listed checks. The `source` paths refer to the checkout
recorded in the report.

Use the tag picker story to try toggling or creating a tag. In production,
[the group editor](../desktop/src/features/settings/tags/TicketTagGroupEditDialog.tsx)
stages those choices until review and save. The
[library filter](../desktop/src/features/tags/LibraryTagControls.tsx) changes which
Documents or Files are shown. Edit Tags in the Document editor or File Details
to change the saved record. A retryable save failure keeps the prior value and
offers Retry. A group conflict refreshes the checked value and asks for a new
choice. The library filter stays in place.

For a proposed change, inspect both the inventory and the existing affected report:

```sh
npm run --silent find --workspace @ticketd/design-system -- --affected apps/desktop/src/components/ui/choice-list.tsx
```

Direct importers show local file dependencies, including re-exports and literal
dynamic imports. Indirect consumers trace through those imports to other
production modules. Runtime evidence points to maintained usage and tests.
Review `uncertain` and `cleanup` with R01 before retiring an export or file.
The fixture test shows how adding an export, adding a re-export, and losing an
approved example change the inventory, then restores the original report.
