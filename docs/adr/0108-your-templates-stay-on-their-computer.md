# 0108. Your templates stay on their computer, and saving leaves private texts out

Status · Accepted

## Context

A person saves their setup as a template to pass it on. Their instructions, tag
names and outcome names can hold links, folders, addresses and keys that only
they should have. The templates and drafts themselves need a home too.

## Decision

A template made from a Workspace is built from names, never from records or
IDs, and is read back with the same reader as any file. Links to ticketd records
are removed, because they mean nothing elsewhere.

Before a file is written, the core looks for the usual shapes of links, folders,
addresses and keys in every string of the file, without knowing its layout, so a
new entry is covered by itself. Each find is left out unless the person keeps it.
In running text a find reads `[left out]`. In a name it reads `left-out`, the
same everywhere, so parts still point to each other; a second name reads
`left-out-2`. The search can miss some,
and every place that saves says so.

Your templates and drafts are one local table. A backup holds it. Sync and
export do not: what travels is the file. A draft carries a revision, so that a
person and a builder's Chat cannot overwrite each other. An Agent may save a
draft, never write your setup to a file and never add a template.

A draft may be unfinished. It is read for its shape and says what is still
missing; keeping or using it needs the whole check.

## Consequences

Two computers of one person have their own lists. Syncing them can be added
later without changing the file or the table's meaning. Removing more than was
needed is a nuisance a person fixes by keeping a find; removing less leaks, so
the search errs towards leaving out.
