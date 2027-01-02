# 0107. The app reads a template as the command does

Status · Accepted

## Context

The app shows templates that ship with ticketd and adds them. `ticketd template`
adds the same files. Both have to give the same result from the same file.

## Decision

A built-in template is a file compiled into core. The app is given its text and
hands that text back to preview and add it, so core reads it exactly as it reads
a file the command is given. The app holds no rules about what a template does:
what is new, what is yours, where tickets go and what can't work are core's
answers. A choice of steps for the tickets of a taken type is part of the choice
that preview and add share (`--move` in the command). A preview names a choice by
Workflow, status and Step name, because a new Workflow gets new IDs each time.

The app reads the file only to draw it: the gallery, the parts and the example.

## Consequences

A new built-in template is a file and one line in core. A change to the format is
made in core and in the app's reader of it. Which template was added in a window
is remembered there only to offer Undo again; the receipt in the Workspace stays
the record.
