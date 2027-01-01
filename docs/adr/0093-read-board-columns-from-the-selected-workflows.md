# 0093. Read Board columns from the selected Workflows

Status: Accepted

In a Workspace with types, a Board or grouped list projects its Project or
Plan and type selection to a set of effective workflow owners using the core
status resolver. A single owner with named steps supplies the ordered columns.
Several owners share the common kind columns. Search, tags, status filters
and pagination narrow the tickets inside the columns. The no-types path
retains the existing view rules.

Resolve distinct Project and type pairs before resolving owners. Group
stored status pairs in SQLite and apply default steps to the grouped result.
An exact filter can seek an explicitly stored ID or use the indexed pairs that
imply a default. A name filter resolves all relevant step IDs with that name.
A kind drop continues to submit the kind, so the core can choose the
ticket's current default under the write lock.

Inferring a Board from its loaded cards would make columns change as the
person searches or pages. Storing a second workflow or status value per ticket
would create another write and sync invariant. The core reads the existing
status pair and definition data instead.
