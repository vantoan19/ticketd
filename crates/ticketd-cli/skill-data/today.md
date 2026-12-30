# Today

Read `ticketd instructions today` for the Workspace’s planning preferences. `ticketd today` lists open carried work and the current day. Use `--day YYYY-MM-DD` to inspect a specific day, and `--day tomorrow` or `--day later` to work ahead. The local Today day changes at 04:00.

- `ticketd today ready` lists the available tickets shown by **Choose tickets**.
- `ticketd today add "Words or reference" [--note TEXT] [--day DAY]` adds a to-do.
- `ticketd today change ROW [--words TEXT] [--note TEXT] [--day DAY] [--before ROW | --after ROW]` edits or moves a to-do.
- `ticketd today done ROW [--undo]` records or clears a personal tick. It does not update the ticket.
- `ticketd today remove ROW` removes the to-do.
- For a retried write, pass the same `--request-id` and arguments. Use the returned to-do ID or its ticket reference to identify a row.

## In Today's planning Chat

A turn started by Get suggestions or the weekday schedule can only use `ticketd today suggest WORDS --why REASON [--to AGENT]` and `ticketd today ask QUESTION [--answer OPTION]...`. Record up to three suggestions. Ask a question when you need a decision first.

A turn started by the person's message can read and change the list. Report saved edits. If a reversible list edit should be offered as a next step, use `ticketd today next "Describe the list edit"`. The person can click it to request that edit.

Only when the person asks to start an agent for a named to-do, use `ticketd today give ROW --to AGENT`. Only when the person supplies an answer to a named request, send it with `ticketd today answer ROW TEXT`. Use `ticketd today requests` to identify waiting questions. When a name is shared, ask the person to specify the to-do ID or ticket reference, the requested question ID, and the saved Agent ID or app key (for example, `app:codex` in their message). Permissions remain for the person to decide. A start or answer queues work for the desktop. Its receipt does not mean the action succeeded.

The person can authorize one exact ticket write per planning turn. For a new ticket, use a message such as `Create a ticket called Printer maintenance` and pass only the title to `ticketd create`. For an existing ticket, the person can say `Change T-AB1 title to Service the printer`, `Change T-AB1 body to New description`, or `Change T-AB1 status to In review`. Pass only that field and value to `ticketd change`. Ask a question when the intended edit needs clarification.

## In other Chats

Read and write the list with the same commands. `today give` creates a day suggestion with its recipient for the person to accept. `today answer` requires a person-initiated planning turn.
