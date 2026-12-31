# Write a ticket source extension

A ticket source extension connects a tracker to ticketd. The extension translates
tracker data into Contract 2. ticketd manages source connections, runs discovery
and refresh, and stores the results. You can use any language that reads and
writes UTF-8 on standard input and output.

## Try the TypeScript example

From the ticketd checkout, use the Node version in [`.nvmrc`](../../.nvmrc)
and a ticketd CLI that supports Contract 2. Make sure `node` is on the PATH of
the process that launches the CLI or desktop. The [example package](../../examples/ticket-source-example-ts)
uses synthetic issues and makes no network requests. Open the ticketd desktop
app for this Workspace before running the commands.

```sh
ticketd source extension link examples/ticket-source-example-ts
ticketd source conformance example-tracker --set board=Demo --strict \
  --past-end-cursor fixture-end \
  --skip-check 'typed_closure=the example fixture has no typed closure cases'
```

The link returns the extension registration. The conformance report should have
`"passed":true`, including a passed `cancellation` check. Each skipped check
has a reason. In **Settings › Ticket sources**, add an **Example Tracker** connection
with board `Demo`, preview the matches, and save. Select **Sync now** to import
the two sample issues. The same setup and refresh are available in the CLI.

```sh
ticketd source add example-tracker --set board=Demo
ticketd source example-tracker refresh
```

Use the connection ID returned in `source.id` if it differs from `example-tracker`.
The example's `Sign-in` board accepts a nonblank synthetic API key and shows how
a tracker can require a credential only for some settings.

## Package and link your extension

Put the runnable program and a file named `ticketd-source.json` in one folder.
This manifest launches an executable named `tracker` from a POSIX package.

```json
{
  "id": "sample-tracker",
  "version": "0.1.0",
  "executable": "./tracker",
  "hosts": []
}
```

| Field        | Meaning                                                                                                                                                                                                                      |
| ------------ | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `id`         | Stable provider ID. Start with a lowercase ASCII letter, use lowercase ASCII letters, digits and hyphens, and end with a letter or digit. The maximum is 64 characters. Built-in IDs and reserved CLI names are unavailable. |
| `version`    | Extension version, also returned by `describe`. This is separate from the protocol version.                                                                                                                                  |
| `executable` | A PATH command or a relative path inside the package such as `./tracker` or `./tracker.exe`. A PATH command can launch an interpreter.                                                                                       |
| `args`       | Optional array of argument strings passed directly to the program. Paths such as `tracker.ts` resolve from the package directory.                                                                                            |
| `hosts`      | Optional array of declared network hostnames or IP addresses. ticketd displays them at approval and in Settings.                                                                                                             |
| `env`        | Optional array of extra environment variable names. Use letters, digits and underscores.                                                                                                                                     |

The provider IDs `github`, `linear`, `notion` and `atlassian` are reserved even
when the corresponding service is absent. Existing registrations continue to
work. To add or link a new copy, choose an unreserved ID.

Both `add` and `link` open a dialog in the ticketd window. Review the command,
folder, declared hosts and saved connections whose keys the program can use.
The command waits for your decision. Typing yes in the terminal has no effect.

Run `ticketd source extension link PATH` on your build folder. After approval,
linking runs a startup handshake and records the folder as **Development**. Rebuild the
executable in place and run conformance again. Relink when you change the
manifest or the description returned by the executable, since ticketd caches
the registration and description. Use `ticketd source extension list` to
inspect registrations and `ticketd source extension remove ID` to remove one.
For a debug build, set `TICKETD_TEST_WORKSPACE` to an absolute SQLite file path
and `TICKETD_SOURCE_EXTENSIONS_DIR` to a separate absolute directory. Use the
same environment for the app and CLI and verify the database path before linking
or adding a connection.

```sh
mkdir -p target/source-author
export TICKETD_TEST_WORKSPACE="$PWD/target/source-author/workspace.sqlite3"
export TICKETD_SOURCE_EXTENSIONS_DIR="$PWD/target/source-author/extensions"
ticketd workspace
```

The [disposable Workspace setup](../operations/development.md#use-a-disposable-workspace)
has native Windows examples.

To install a copy, run `ticketd source extension add PATH`.
Review the package, its dependencies and any
interpreter it launches. Extensions run as your OS user with access to its
files and network. The host list informs approval. The installed copy must
contain regular files and directories. For a bare command, ticketd checks the
package, then absolute folders on the launch PATH. On macOS, if neither finds
the program, ticketd also checks absolute folders on the login shell's PATH.
It keeps the resolved absolute path you approve, even if PATH changes later.
ticketd checks the installed folder's hash before use and blocks a changed
copy until you add it again. A linked folder runs its current contents
without that hash check.

## Speak Contract 2

Use the [Contract 2 JSON Schema](source-extensions/contract-2.schema.json) for
the complete wire shapes. Each message is one JSON-RPC 2.0 object on a single
UTF-8 line ending in a newline, within the 4 MiB frame limit. Write only
protocol traffic to stdout and send diagnostics to stderr. Reply with the
request's numeric `id` and exactly one of `result` or `error`.

`describe` is the first request. Its `params` contain the host's
`contract_versions` and `pid`. Return the versions you support and select a
shared version. For example, a minimal Contract 2 description can return the response shown below. Serialize it on one line.

```json
{
  "jsonrpc": "2.0",
  "id": 1,
  "result": {
    "contract_versions": [2],
    "contract_version": 2,
    "version": "0.1.0",
    "description": {
      "provider": "sample-tracker",
      "name": "Sample Tracker",
      "contract_version": 2,
      "capabilities": ["discover", "fetch"],
      "schema": { "fields": [] },
      "presentation": {}
    }
  }
}
```

If no offered version is supported, return your version list and extension
version. Omit `contract_version` and `description` or set them to `null`. At a
successful handshake, the provider ID and extension version must match the
manifest. Change the contract version for changes to existing behavior or
required shapes. An optional addition can use the same version. ticketd ignores
capabilities and conversation event kinds it does not recognize. A description
that uses a new settings field type requires a ticketd version that supports it.

Every operation after `describe` includes an explicit `connection_id` and
`config`. Use the current config for the current request. Two connections can
use the same extension with different accounts, sites or discovery rules.

| Method             | Result                                                                                                                                              |
| ------------------ | --------------------------------------------------------------------------------------------------------------------------------------------------- |
| `check_connection` | Verified account and site, plus derived discovery and publication settings.                                                                         |
| `validate`         | Settings problems. Return an empty array for valid settings, or return a problem with a `field` key for one input or without it for the whole form. |
| `options`          | Choices for the requested dynamic setting, using its `field`, `query` and current settings.                                                         |
| `discover`         | One page of matching issues, with `next_cursor` for the next page or `null` to finish.                                                              |
| `fetch`            | The current issue identified by `reference`.                                                                                                        |
| `conversation`     | Comments and timeline events. Declare `comments` to enable this operation.                                                                          |
| `publish`          | The newly created open issue.                                                                                                                       |
| `locate`           | The matching issue within the supplied destination.                                                                                                 |
| `find_published`   | Possible matches for a publication after ticketd could not confirm the outcome.                                                                     |

Declare `discover` and `fetch` for every extension. Implement `publish`,
`locate` and `find_published` together before declaring `publish`. For a
minimal read-only extension with an empty schema, implement `validate` as
an empty array. This is a minimal `check_connection` result.

```json
{
  "connection": { "account": "demo", "site": "" },
  "derived": {
    "partitions": [""],
    "discovery_scope": "",
    "publication": { "destinations": [], "case_insensitive": false }
  }
}
```

The empty site and partition identify a single-site tracker read as one
whole. Use canonical site and partition keys. Partition keys must identify
the same part across all accounts and sites of the provider. Set `account_id`
when the display label can change or is shared. The
`discovery_scope` key is stable for a particular set of filters and empty
when discovery reads the whole partition.
During setup, `check_connection` may receive credentials before discovery
settings are complete. Verify the account first. If this source requires a
discovery target and none has been chosen, return empty partitions and
destinations. Previewing and saving still require a complete configuration.
Publication can supply `destination_labels` with the canonical destination strings
as keys. Ticketd uses these labels in the preview and sends the canonical value.
The `find_published` search carries `account_id` when supplied, otherwise the
account label.

A trivial fixture can return one fixed issue from its first discovery page
and return the same issue by identity from `fetch`. A page is
`{ "issues": [ISSUE], "next_cursor": null, "skipped": [] }`. The schema's
`ExternalIssue` definition lists the fields for `ISSUE`. Supply UTC timestamps
in RFC 3339 format. Use an opaque immutable
ID unique across all accounts and sites of this provider, with the provider in
`reference.identity`. Each `reference.partition` matches a partition from
`check_connection`. If the issue belongs to a hosted code repository, its
optional `repository` is the Project remote in `host/owner/name` form. Supply
the lowercase web host and leave the field absent when the repository is
unknown. Ticketd uses this value to route new issues to matching projects.
Use the tracker's typed state for `state.category`, with
its original state name in `state.name`. The categories are `open`,
`completed`, `not_planned`, `duplicate` and `unknown`. An absent or
inaccessible issue is an error. Only positive tracker evidence can confirm a
terminal state. Comment and event IDs are stable across repeated reads.

For conversation events, `state_changed` carries the destination category
and the workflow state name as its subject. `marked_duplicate` and
`unmarked_duplicate` describe this issue's link to an original.
`duplicate_added` and `duplicate_removed` describe links from other issues to
this one. Use the related issue's display identifier as the subject.
`closed` and `reopened` carry lifecycle evidence.

Honor `page_size` and treat the cursor as an opaque continuation that belongs
to the extension. An empty page may still have a continuation. A valid cursor
beyond the last page returns an empty page without a continuation.

## Lifecycle, progress and cancellation

The desktop starts one process per connection on demand and stops it after five
idle minutes or at quit. The CLI closes its processes before returning. Exit
when stdin closes. The host manages the process tree and stops descendants on
forced shutdown. A crash fails the call. The host restarts the process on the
next call until the connection reaches five crashes within three minutes, or
switches it off after three consecutive request or handshake timeouts.
**Retry** clears those limits.

Removing or replacing an extension revokes that specific approval. ticketd
keeps saved Source connections and previously committed Ticket data. Other
extensions keep running. A host that sees an approval revoked cancels any
active request, then closes stdin and stops the affected process tree. A
separate ticketd process notices the change on a subsequent registry check.
Request handoff requires a current approval. If an approval is retired after
publication is sent, ticketd keeps any confirmed receipt for reconciliation
without automatically attaching the issue.
The operation that changed the registration waits a bounded time for the
children it owns. The owning host reports when it cannot confirm exit. If it
reports an unconfirmed shutdown, quit and restart ticketd before retrying.

The handshake, including the process's start, has 15 seconds. An ordinary
request has a 30-second inactivity timeout and a five-minute hard deadline. To keep a long call active, send a
`progress` notification with the active request's ID and the amount of work
completed within that request. Omit `total` when unknown.

```json
{
  "jsonrpc": "2.0",
  "method": "progress",
  "params": { "id": 7, "completed": 42, "total": 100 }
}
```

Reply to an unrecognized request method with JSON-RPC error code `-32601`
(method not found). Ignore notifications with unrecognized methods.

Keep reading stdin while a request is in flight. If a person cancels or the
call times out after the request was fully sent, ticketd sends a notification.
The host also sends it when an approval is retired after request handoff.

```json
{ "jsonrpc": "2.0", "method": "cancel", "params": { "id": 7 } }
```

Stop the matching work and progress, then send one terminal response to the
original request ID. The notification itself has no response.

```json
{
  "jsonrpc": "2.0",
  "id": 7,
  "error": { "code": -32800, "message": "Request canceled" }
}
```

A response can cross the cancel notification. ticketd discards it except for a
confirmed publication receipt when retirement triggered cancellation. That
receipt remains available for reconciliation without attaching the issue.
If the process sends no terminal response within about two seconds,
ticketd terminates the process tree. The next request starts a new process.

To try cancellation with your linked extension, start **Sync now** in
**Settings › Ticket sources** and select **Cancel sync**. In an interactive terminal,
`ticketd source CONNECTION refresh` reports progress on stderr and stops
with exit status 130 when you press Ctrl+C.

## Report errors

Use JSON-RPC error code `-32000` for tracker and configuration errors. Put
a stable `code`, its matching `class`, and a message for the person in
`error.data`. This error reports a rejected credential.

```json
{
  "jsonrpc": "2.0",
  "id": 7,
  "error": {
    "code": -32000,
    "message": "Source operation failed",
    "data": {
      "code": "unauthenticated",
      "class": "auth",
      "message": "The tracker rejected the API key."
    }
  }
}
```

| Class       | Codes                                            |
| ----------- | ------------------------------------------------ |
| `config`    | `invalid_configuration`, `not_found`, `rejected` |
| `auth`      | `unauthenticated`, `forbidden`                   |
| `transient` | `rate_limited`, `unavailable`, `not_sent`        |
| `system`    | `protocol`, `unsupported`                        |

Keep the message actionable and free of private content. An optional
`data.detail` accepts up to 80 lower-case ASCII letters, digits, underscores
or hyphens for wire compatibility. ticketd logs its own error kind and leaves
out extension messages and detail codes.

For `invalid_configuration`, `data.fields` can describe faulty inputs. For
`rate_limited`, `data.retry_after_secs` can give an integer delay.
`unauthenticated` opens the **Needs sign-in** flow. Use `forbidden` for known
access denial.

For publication, use `not_sent` when the request could not have reached the
tracker and `rejected` when the tracker explicitly refused to create the issue.
Any other error leaves the publication unresolved. For example, if creation
succeeds and a follow-up read is rate limited, return `rate_limited`. ticketd
keeps that failure and checks for a created issue before allowing another write.
In `find_published`, report the search as complete only if you finished
reading the relevant issues in that destination and can trust the lower bound.
A connection check can report the tracker’s current RFC 3339 `tracker_time`
when the tracker provides it. ticketd keeps that time for the mutation and sends
the derived `tracker_since` during recovery. A device-clock `since` alone can miss
a committed issue if the device is ahead. With no reliable lower bound, use a
bounded search for candidates and leave the result incomplete. A connector
that needs this clock for safe recovery can set
`publication_requires_tracker_time`. ticketd refuses to send a mutation if
that check has no usable tracker time.

## Describe forms and presentation

The `description.schema` defines the same settings for the desktop and CLI.
Use `text` for a single value, `multi_select` for an ordered list with static or
dynamic choices, `secret` for a credential and `link` for an informational
HTTPS link. A field can set `required`, `help`, `placeholder`, an
applicable pattern with a corrective message, or `advanced`. A `show_if`
references another field and the dependent value is omitted when the other field
is empty or hidden. A dynamic choice can declare input dependencies through
`options.depends_on`. ticketd combines schema checks with `validate` before
discovery. Return actionable feedback for combinations the schema alone
cannot express.

Put presentation in `description.presentation`. Use a monochrome SVG icon
(up to 16 KiB), an `issue_name.separator` for splitting the displayed locator
into place and number, `sign_in` hints for desktop and terminal,
`discovery_note` to describe the scope and `target` to identify the primary
discovery field. An optional `connection_link` supplies the `label` and HTTPS
`url` for the connector's website in a saved connection's sync status card.
ticketd renders settings, sign-in and issue details with its own components.
It displays the hosts from the manifest.

## Supplying credentials

Set a field's type to `secret` for every credential. ticketd supplies its
current value in an operation's `config`, using a keychain reference for a saved
credential. Treat values as request-scoped. Keep them out of files, process
environment, results, stderr and error messages, including raw HTTP errors.
ticketd rejects results echoing a known credential and redacts known values
and common encodings from extension diagnostics. Raw extension stderr can
contain private data and stays in bounded local logs. The desktop Diagnostics
export includes line counts for recent source log files.

The extension starts in its registered folder. It inherits a restricted set of
OS, locale, PATH, temporary-directory and proxy variables, plus those declared in
`env`. ticketd strips variables with the `TICKETD_` prefix, including
credential overrides.

Enter credentials in the connection form under **Settings › Ticket sources**. Use
**Needs sign-in → Re-enter credentials** when the tracker rejects them.
In the CLI, pipe a JSON object with credential fields to
`ticketd source CONNECTION sign-in --config-file -`. At setup, use
`ticketd source add PROVIDER --config-file -` to read settings and
credentials from stdin.

When a connection's address changes, enter its saved credentials again in
the same form or with `ticketd source CONNECTION edit --config-file -`.
This also applies to unsaved checks, previews and dynamic choices. Contract 2
doesn't identify the address field, so ticketd checks every text field that
looks like a URL or hostname before or after the edit. Other changes keep
the saved credentials. Unset active overrides for this connection before
changing its address. When you save a different address, ticketd assigns
fresh override names to every credential field, including hidden fields.
An old shell's variables stay ineligible even if you change the address back.

Run `ticketd source CONNECTION show` to find the current names. Under
`credential_overrides`, each credential field has a `variable` for a direct
value and a `command` for a password command. Neither value is shown.
Use these names when updating a shell or launcher after an address change.

For each request ticketd checks the current draft value, direct environment
override, password command, session store, then OS keychain. The environment
variable starts as `TICKETD_SOURCE_<CONNECTION>_<FIELD>`. Uppercase the connection ID
and field key and replace characters outside ASCII letters and digits with
underscores. After an address change an identifier appears between the
connection ID and the field key. The `_COMMAND` suffix selects a password
command. This example uses 1Password with the initial name.

```sh
export TICKETD_SOURCE_EXAMPLE_TRACKER_API_KEY_COMMAND='["op","read","op://Example/Tracker/credential"]'
ticketd source example-tracker refresh
```

A password command is a JSON array with executable and argument strings.
ticketd runs it directly with no shell or interactive input and waits up to
five seconds for UTF-8 stdout. Keep secret literals out of its arguments.
Set these variables in the environment of the CLI or the desktop launcher.
A removed connection’s ID and environment override names stay reserved on this
device. A replacement connection receives a new ID.

On Linux, without an available Secret Service, entered credentials last until
the ticketd process exits. If the keychain is locked or denies ticketd access,
unlock it or allow access and retry. A rebuilt or ad hoc macOS binary may need
permission to read an entry saved by a different executable. Windows credentials
can use several Credential Manager entries. Windows enterprise policy can roam
those entries while their references stay on the device.

Removing a connection takes effect even while its keychain entry is inaccessible.
ticketd retries the deletion the next time the Workspace opens. Portable backups,
exports and sync omit credentials and their references. Restoring a backup or
local safety copy keeps the destination device's current connections and their keys.

## Run conformance

Run `ticketd source conformance PROVIDER` against the registered extension
using synthetic or test data. Supply ordinary settings with `--set KEY=VALUE`
or use `--config-file -` to pipe a JSON object of settings and credentials.
Supply extension credentials explicitly in that JSON for each test run.
Saved connection and shared environment overrides are excluded from conformance.
The CLI prints a JSON report and exits with an error when a check fails.

- The default run reads only. It checks version refusal, connection validation,
  discovery and stable identity, and exercises declared capabilities when the
  data allows it.
- `--strict` requires an issue to sample and fetch, and requires a process
  extension to report progress so the suite can cancel discovery and confirm
  that cancellation was acknowledged. A small synthetic delay in an abortable
  discovery request is enough to exercise the path. Strict mode applies to
  first-party extensions.
- `--publish DESTINATION` permits one actual issue creation and checks
  `locate` and recovery search. Use a dedicated test destination. The issue
  remains there for inspection.

Every skipped check includes its reason. In strict mode, a check that could
apply but needs data the suite didn't observe fails unless you provide that
data or `--skip-check CHECK=REASON`. The option cannot turn a failed check into
a pass. Capability inapplicability and read-only publication skips have
automatic reasons. A conversation whose membership changes between reads is
inconclusive. Use a stable fixture to check entry IDs.

Use `--past-end-cursor CURSOR` for a valid opaque cursor your fixture recognizes
after its last page. Use `--closure-probes FILE` with a JSON object whose `open`,
`completed`, `no_reason`, `unknown_reason`, `missing` and `unreadable` keys
each hold an `ExternalRef`. The two unrecognized closures must produce
`unknown`, and missing or unreadable issues must fail. For a strict one-write
run, give `publication_failure_outcomes` a skip reason and cover refusal and
lost replies in a controlled fixture where no real issue will be created.

## Rust SDK

The [`ticketd-source-sdk` crate](../../crates/ticketd-source-sdk) supplies typed
models, handshake negotiation, the stdio loop, and error envelopes. Add it as
a Git dependency from the ticketd repository.

```sh
cargo add --git https://github.com/vantoan19/ticketd ticketd-source-sdk
```

Pin a tested commit with Cargo's `--rev` when distributing your extension.
Use the Rust toolchain in [`rust-toolchain.toml`](../../rust-toolchain.toml).
Implement `Extension` with your description, connection check, discovery and
fetch, then call `serve_stdio` from your entry point. Add validation, dynamic
choices or conversation as needed. To offer publication, implement the
`Publication` trait and expose it through `Extension::publication`. The SDK
derives the `publish` capability from that implementation. Read the current
connection ID from `RequestContext`. Report progress with `RequestContext::progress`
and check `is_canceled` before network calls and between pages. Keep I/O
bounded so cancellation can be acknowledged promptly. Use `serve` with supplied
streams for protocol tests.

Call the server with your extension version and your implementation of the
trait. This entry point uses an implementation named `Tracker`.

```rust
fn main() -> std::io::Result<()> {
    ticketd_source_sdk::serve_stdio(env!("CARGO_PKG_VERSION"), Tracker)
}
```

Build the binary, put it alongside the manifest in the folder you link, and
use the same conformance command as for any other language. The
[Linear adapter](../../crates/ticketd-source-linear) is a Rust implementation of
the contract. The SDK is available as a Git dependency while live Linear
verification is pending.
