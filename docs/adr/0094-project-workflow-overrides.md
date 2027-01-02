# 0094. Resolve Project Workflow choices without duplicating shared definitions

**Status**: Accepted.

## Context

A Project can change a shared Workflow for its own tickets. Projects that already kept built-in or private statuses must retain those statuses for types created later. Desktops can make the same copy and edit different steps before syncing.

## Decision

Store each type’s Project choices by Project ID. Resolve an available explicit Workflow first, then a Project’s kept statuses, then a copy of the type’s Workflow in that Project, then the Workspace definition or Everyday. An explicit **Own** uses the Project’s kept statuses. A new private or built-in choice made while the Workspace has types takes effect for untyped tickets and for types that explicitly choose **Own**. Plans leave placement unchanged.

Derive the copy and step IDs from the Project and original definition. Keep the original contents of a locally created copy as the common ancestor for a concurrent first sync. Each step’s own fields merge separately. The copy carries no device-local Automation switches.

The setup transaction saves a copy and its first edit together. It preserves the step represented by a ticket and includes movement of existing tickets in reviewed changes such as restoring the Workspace Workflow. Sync keeps the requested step separately when it cannot display that step yet.

## Consequences

A later Workspace edit does not edit the Project’s copied steps. Different Projects can choose a Workflow for the same type without creating a sync conflict. Deletion and Undo use the existing Workflow setup transaction and receipt, including its revision checks. Older desktops preserve the newer Project and type files through format 25.
