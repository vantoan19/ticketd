use std::collections::BTreeMap;

use super::named::{Migration, ordered};
use crate::Error;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ChangeToken {
    Moves,
    Unchanged,
}

#[cfg_attr(not(test), allow(dead_code))] // Omission reasons are checked by the storage policy test.
pub(crate) enum Export {
    Columns(&'static str, &'static [(&'static str, &'static str)]),
    Omitted(&'static str),
}

pub(crate) struct Table {
    pub(crate) name: &'static str,
    pub(crate) export: Export,
    pub(crate) change_token: ChangeToken,
    legacy_export_order: Option<u16>,
}

impl Table {
    pub(crate) const fn exported(
        name: &'static str,
        columns: &'static str,
        change_token: ChangeToken,
    ) -> Self {
        Self::exported_with_omissions(name, columns, &[], change_token)
    }

    pub(crate) const fn exported_with_omissions(
        name: &'static str,
        columns: &'static str,
        omitted: &'static [(&'static str, &'static str)],
        change_token: ChangeToken,
    ) -> Self {
        Self {
            name,
            change_token,
            export: Export::Columns(columns, omitted),
            legacy_export_order: None,
        }
    }

    pub(crate) const fn omitted(
        name: &'static str,
        reason: &'static str,
        change_token: ChangeToken,
    ) -> Self {
        Self {
            name,
            change_token,
            export: Export::Omitted(reason),
            legacy_export_order: None,
        }
    }

    pub(crate) const fn legacy_export_order(mut self, position: u16) -> Self {
        self.legacy_export_order = Some(position);
        self
    }
}

pub(crate) struct Storage {
    pub(crate) baseline: &'static [Table],
    pub(crate) migrations: &'static [Migration],
}

impl Storage {
    pub(crate) const fn baseline(tables: &'static [Table]) -> Self {
        Self {
            baseline: tables,
            migrations: &[],
        }
    }
}

pub(super) fn migrations() -> impl Iterator<Item = &'static Migration> {
    RECORDS.iter().flat_map(|record| record.migrations)
}

pub(super) fn current() -> Result<BTreeMap<&'static str, &'static Table>, Error> {
    let mut tables = BTreeMap::new();
    for table in RECORDS.iter().flat_map(|record| record.baseline) {
        if tables.insert(table.name, table).is_some() {
            return Err(Error::Backup(format!(
                "duplicate storage policy for {}",
                table.name
            )));
        }
    }
    for migration in ordered(migrations())? {
        for table in migration.tables {
            tables.insert(table.name, table);
        }
    }
    Ok(tables)
}

pub(crate) fn exported_tables() -> Result<Vec<(&'static str, &'static str)>, Error> {
    // Some builds serialize JSON objects in insertion order. Keep those exports
    // stable and append newly exported tables by name.
    let legacy_order: BTreeMap<_, _> = RECORDS
        .iter()
        .flat_map(|record| record.baseline)
        .filter_map(|table| {
            table
                .legacy_export_order
                .map(|position| (table.name, position))
        })
        .collect();
    let mut tables: Vec<_> = current()?
        .into_iter()
        .filter_map(|(name, table)| match table.export {
            Export::Columns(columns, _) => Some((name, columns)),
            Export::Omitted(_) => None,
        })
        .collect();
    tables.sort_by_key(|(name, _)| (legacy_order.get(name).copied().unwrap_or(u16::MAX), *name));
    Ok(tables)
}

// Register each storage owner once. Later changes to a registered record stay with it.
const RECORDS: &[Storage] = &[
    Storage::baseline(&[Table::omitted(
        "workspace_migrations",
        "the compatibility ledger used to validate Workspaces and backups",
        ChangeToken::Unchanged,
    )]),
    crate::activities::STORAGE,
    crate::attachment_current_work::STORAGE,
    crate::attachment_retention::STORAGE,
    crate::attachment_revisions::STORAGE,
    crate::attachment_revisions::merge::STORAGE,
    crate::attachments::STORAGE,
    crate::automation_agents::STORAGE,
    crate::automation_background::STORAGE,
    crate::automation_runs::STORAGE,
    crate::automations::STORAGE,
    crate::backlinks::STORAGE,
    crate::backup::STORAGE,
    crate::change_token::STORAGE,
    crate::chats::STORAGE,
    crate::chats::attachments::STORAGE,
    crate::chats::background_tasks::STORAGE,
    crate::chats::credit::STORAGE,
    crate::chats::journal::STORAGE,
    crate::chats::sub_agents::STORAGE,
    crate::chats::ticket_work::STORAGE,
    crate::device::STORAGE,
    crate::document_links::STORAGE,
    crate::documents::STORAGE,
    crate::drive::STORAGE,
    crate::drive::uploads::STORAGE,
    crate::duplicates::STORAGE,
    crate::embedded_attachments::STORAGE,
    crate::events::STORAGE,
    crate::evidence::STORAGE,
    crate::format::STORAGE,
    crate::hierarchy::STORAGE,
    crate::history::STORAGE,
    crate::inbox::STORAGE,
    crate::instructions::STORAGE,
    crate::managed_worktrees::STORAGE,
    crate::plan_records::STORAGE,
    crate::plans::STORAGE,
    crate::projects::STORAGE,
    crate::provenance::STORAGE,
    crate::relationships::STORAGE,
    crate::retry::STORAGE,
    crate::scoped_tags::STORAGE,
    crate::search::STORAGE,
    crate::source::conversation::STORAGE,
    crate::source::credentials::STORAGE,
    crate::source::freshness::STORAGE,
    crate::source::github_integration::STORAGE,
    crate::source::STORAGE,
    crate::source::publication::STORAGE,
    crate::source::tracking::STORAGE,
    crate::sync::capture::STORAGE,
    crate::sync::engine::STORAGE,
    crate::sync::setup::STORAGE,
    crate::sync::ticket_tags::STORAGE,
    crate::tags::STORAGE,
    crate::ticket_documents::STORAGE,
    crate::ticket_tag_group_organizing::STORAGE,
    crate::ticket_tag_groups::STORAGE,
    crate::ticket_tag_moves::undo_guards::STORAGE,
    crate::upload_destination::STORAGE,
    crate::versions::STORAGE,
];
