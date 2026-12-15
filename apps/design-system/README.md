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
