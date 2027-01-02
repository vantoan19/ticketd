# Open files outside a Chat folder on deliberate activation

## Context

People want to view a working file in Downloads, a scratch folder, or another
project without moving it. A Chat transcript, inline image, or preview page can
contain arbitrary paths. On Windows, even an existence check on a network path
can try to sign in to another computer with the person's account.

## Decision

Keep passive reads scoped to the Chat's local execution folder. The desktop can
offer a separate Open action when a path exists outside that scope or cannot be
verified there. The action requires a trusted pointer or keyboard event on the
top-level Chat's own control. The control reads its target from the Chat view.
Rendered HTML, iframe messages, and harness commands supply no activation.
Use a dedicated command restricted to the main app window. The trusted app
owns activation. The window label alone does not prove a click.

Resolve the Chat and Workspace generation in the command. Recheck them after
consent and before delivering the preview. The command opens a native prompt
before contacting a named network share or requesting online-only contents.
Consent remains inside that invocation. A prompt can neither mint a reusable
grant nor authorize an edited destination. Closing the prompt cancels the open.

Check path syntax before filesystem access. Walk independently verified local
directory components with no-follow opens. Refuse device names, alternate data
streams, non-regular files, and ambiguous paths. Resolve a supported link from
its local entry and check its destination before opening it. Keep the directory
and file handles through the bounded content read. Refuse an unresolved drive
mapping, mount, or reparse point when the platform cannot identify its exact
destination safely.

On Windows, the deliberate path resolves a drive letter against the local
Mount Manager inventory and uses the volume GUID for the handle walk. A named
UNC path uses network consent. A non-reparse offline file uses separate
download consent. Unknown provider tags, cloud placeholder directories, and
mapped drive aliases are refused. macOS and Linux retain their conservative
mount checks, including refusal of remote mounts and macOS dataless entries
where the safe native walk cannot authorize the destination.

## Consequences

An ordinary verified local file needs one deliberate activation. Requiring the
native picker for every outside file would make that interaction take an extra
step. A generic file command with a caller-supplied click flag would allow
automated paths to claim the same authority. The dedicated command relies on
the trusted top-level shell and the operating system's user boundary.

Outside previews are read-only and use the existing bounded preview types.
Opening produces no agent observation. Preview results carry no authority for
refresh, restoration, navigation, or another path. External open and reveal
retain their existing scoped checks and executable protections.
