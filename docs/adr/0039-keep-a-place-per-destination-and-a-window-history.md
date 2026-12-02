# Keep a place per destination and a window history

Moving around ticketd loses your place. Leaving a sidebar view and coming back resets it, Settings returns only to a view name, and a jump or link can leave you unsure where Back goes. The shell held the current view, one remembered view before Settings and one Document return, the ticket workspace hook held scope, filters and selection, and each view held its own flags. There was no history.

## Decision

- One shell-level navigation module owns where you are: the current Destination, the graph shown over it, and the way back that Settings and Documents each remember. The shell and the views read and change them only through it.
- Each Destination keeps its own Place for the session, and the window keeps one history. Views read their starting state from their Destination's Place and report changes to it.
- A way back names a Place, never a path ("← Trash", "Back to login-form.html"). Back (Alt+←, ⌘[ on macOS, the mouse Back button) and Forward retrace the window's history and do what the named way back does.
- There is no global Back button in the title bar.
- Places and history stay in memory, per window, for the session. They are never saved to preferences or synced (ADR 0011). A shown Place does not poll (ADR 0013). A remembered record that no longer exists drops out quietly: when a view recalls its Place it makes one direct existence check (the ticket workspace calls `client.showTicket`, Documents calls `documents.version`, and the Files preview reads the file through its own preview read), not a read through the shared reads module. The check answers only whether the record is still there, and a failure other than "not found" keeps the record. What a Place names, such as a Document's title for Settings' way back, is kept current as the view saves or reads it, rather than looked up when Settings is shown.

## Why

- Scattered state cannot be remembered or replayed. One owner is the only place a Place and a history can be kept consistent.
- A named way back tells the person where one click goes. A global Back button cannot say that, and research found it in Slack, Teams and VS Code, but the accepted design keeps Back on keys, mouse buttons and named ways back.
- Session-only memory keeps personal window state on the device and a new launch clean.

## Rejected

- **A global Back and Forward button in the title bar.** It names no place.
- **Remembering Places across restarts.** It would write window state that belongs to one session.
- **History shared between windows.** Each window is a separate session.

A Place is a typed record the navigation module stores under the Destination's name and a key of the Destination's own (the ticket scopes use their scope). A view reads it when shown and writes it as the person works, in memory with no render. Dropping a record that no longer resolves is the view's job, when it recalls the Place. The ticket scopes were the first to use it.

The navigation module holds the window's history and the way back that Settings and Documents each name. Each Destination that keeps a Place (the ticket scopes, Inbox, Files and Documents) stores it through the module's place store, and Back and Forward restore it without adding a step.
