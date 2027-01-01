# An agent browser belongs to a Turn that a person started

## Context

An agent must not open a browser when nobody asked for work. Harnesses don't
report reliably who started a Turn: a person, the Harness itself or a schedule.
The proof of [ADR 0078](0078-authorize-app-commands-by-live-session.md) says
which session calls. It is the same for every program of that session, and for
every Turn of it.

## Decision

ticketd notes a person's action when that action releases a message. The Turn
counts as theirs once the Harness reports that it took up that message, and the
end of the Turn spends the note. The note is about the release, not the text: a
queued message that ticketd sends later by itself has none. It lives in memory.
What isn't known is refused. Automations never have a browser.

A browser ends with its Turn. Only a page that the person holds, paused or taken
over, outlives it, until 15 minutes after their last input. When the person
hands back after the Turn, ticketd sends one message in their name, and only the
Turn that takes up this message gets the page. When another Turn is stopped or
fails first, the message waits in the paused queue like any other. While somebody
holds the page, the agent gets nothing of it: no text, no picture and no earlier
answer.

Each site needs the person's yes: for one task, as an answer in the Chat, or
from then on, in the settings of this computer. The question names the site, the
agent and what it is for. The yes is saved with what it covers, so a version
that can do more asks again. Taking a site back ends its browsers.

## Consequences

Scheduled work can't use a browser. Sub-agents share the browser of their
session, because they share its proof, and the question says so. A program left
over from an earlier Turn looks like the current one. It can't use old
references and reaches only allowed sites, and the person sees its browser.
