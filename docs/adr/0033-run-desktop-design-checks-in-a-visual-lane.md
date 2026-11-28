# Run desktop design checks in a visual lane

[ADR 0023](0023-ci-runs-the-jobs-a-change-needs.md) makes the change plan choose
which CI jobs a pull request needs. Component tests exercise behavior through
the desktop bridge. The approved Instructions design also depends on rendered
geometry, such as the editor's width, the scrim blur and the placement of menus
and the StatusLine.

The change plan adds a **Visual** lane for desktop changes, including the native
shell and browser fixtures. Changes to the bundled Chat bridge and to shared
CI, toolchain or dependency inputs also plan it. The lane builds the desktop
frontend, renders synthetic Workspace states in Chromium, checks the layout and
interactions in both themes, and fails on page errors and unexpected bridge
calls. The job uploads its captures for review.

A separate lane gives desktop changes a browser layout check and lets a
docs-only change run the fast checks. The existing change plan and required
`CI result` gate also govern the visual job. The gate requires a successful
visual job when planned and a skipped job when unplanned. Adding a browser
fixture or a shared input means checking that the path table schedules its
consumer.
