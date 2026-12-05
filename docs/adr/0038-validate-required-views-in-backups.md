# Validate required views in Workspace backups

## Status

Accepted

## Context

[ADR 0014](0014-the-migration-ladder-defines-the-workspace-format.md) validates a
backup against the schema built by its migration ladder. Recorded status
history and portable origins now use database views. A missing view can prevent
those reads after restore even when the tables and triggers are intact.

## Decision

Extend ADR 0014's backup acceptance rule to require each view in the backup's
format version by name. Build that version in a scratch connection and compare
the required views alongside tables, columns, triggers, and unique indexes.

## Consequences

A backup missing a required view fails inspection before restore. Older backups
are checked against the requirements of the format version they contain.
