# 0115. A template's Agents arrive reading, and one answer for each Workflow gives access

Status · Accepted

## Context

A template brings Agents and says how far each may go at each step. A file from
somebody else must not decide that, and opening twelve steps one by one to allow
it is more than people will do.

## Decision

An added Agent step can only read, and keeps the access the template asks for
until a person allows it. An Agent that already has the name is used and not
changed.

One question for each Workflow names who gets which access. Only a person
answers it, in the app: the command line reads the question and cannot answer,
because an Agent reaches it and can leave its name out. The answer covers what
was shown, so it is refused if a step changed since. It raises each step to what
it asks for and switches on, for this computer, the steps that start by
themselves. It can be taken back. While it stands, the template's Undo is
refused: the Workflow has changed.

The services a template's Agents use are the ones their instructions and their
steps name, as whole words in the service's own spelling. Saving writes those
names; nobody lists them. An app or service that isn't ready is reported with the
Agents that need it, and everything else is added.

## Consequences

A service that no text names is not reported. A word that happens to be a
service's name is. The check of what is ready is the host's: the command line can
ask ticketd's own sign-ins but not which Chat apps are installed, and marks a
service it cannot check.
