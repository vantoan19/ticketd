# Name Workspace migrations

## Decision

Freeze the numbered migration ladder at format 135 and introduce format 136
as the compatibility boundary for named migrations. A build that knows only
the numbered ladder refuses the newer version. Builds that know the new
format check the applied migration IDs when they open a Workspace or inspect
a backup. An unknown ID means the user needs a build that recognizes it.

An early build of this change numbered the epoch 135, the number main then gave
to the Codex account column. The epoch step therefore creates the ledger and each
column only if missing, and adds the Codex account column if missing, so a
Workspace that build left at 135 ends complete at 136.

Declare a migration in the module that owns the affected records, using a
permanent ID and any prerequisite IDs. The runner gives prerequisites priority
and uses ID order to choose among independent steps. A migration must work
whether unrelated steps have already run or are still pending. Changes to the
same storage shape need an explicit dependency when they require an order.
Once committed to a release, keep the ID, prerequisites, migration body and
storage decisions fixed. Fix or extend them with a subsequent migration.

The same owner declares export columns, intentional omissions and change-token
behavior for the affected tables. A named step installs the declared change-token
triggers and the export uses the declarations for the current format. A schema
test compares the declarations with all tables, exported columns and tracking
triggers from a freshly migrated Workspace. A new record module registers its
storage once. Further format changes in that module need only local declarations.

Keep the transaction, foreign-key check and pre-upgrade backup from
[ADR 0014](0014-the-migration-ladder-defines-the-workspace-format.md). Write the
named IDs in the same transaction as the schema and data changes. To validate a
backup, replay exactly its recorded set, including the required views from
[ADR 0038](0038-validate-required-views-in-backups.md). Open the restored
Workspace through the ordinary upgrade path to apply any remaining migrations.

## Consequences

Independent feature branches can add migrations without agreeing on a number.
An incompatible branch or older build that does not recognize an applied ID
refuses the Workspace or backup before writing it. The old numbered ledger and
fixtures still guard historical backups. The Workspace JSON export and the
Drive and S3 sync formats keep their own contracts and versioning.
