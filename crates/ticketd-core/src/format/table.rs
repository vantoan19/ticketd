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

pub(super) fn migrations(records: &[Storage]) -> impl Iterator<Item = &'static Migration> {
    records.iter().flat_map(|record| record.migrations)
}

pub(super) fn current(
    records: &[Storage],
) -> Result<BTreeMap<&'static str, &'static Table>, Error> {
    let mut tables = BTreeMap::new();
    for table in records.iter().flat_map(|record| record.baseline) {
        if tables.insert(table.name, table).is_some() {
            return Err(Error::Backup(format!(
                "duplicate storage policy for {}",
                table.name
            )));
        }
    }
    for migration in ordered(migrations(records))? {
        for table in migration.tables {
            tables.insert(table.name, table);
        }
    }
    Ok(tables)
}

pub(super) fn exported_tables(
    records: &[Storage],
) -> Result<Vec<(&'static str, &'static str)>, Error> {
    // Some builds serialize JSON objects in insertion order. Keep those exports
    // stable and append newly exported tables by name.
    let legacy_order: BTreeMap<_, _> = records
        .iter()
        .flat_map(|record| record.baseline)
        .filter_map(|table| {
            table
                .legacy_export_order
                .map(|position| (table.name, position))
        })
        .collect();
    let mut tables: Vec<_> = current(records)?
        .into_iter()
        .filter_map(|(name, table)| match table.export {
            Export::Columns(columns, _) => Some((name, columns)),
            Export::Omitted(_) => None,
        })
        .collect();
    tables.sort_by_key(|(name, _)| (legacy_order.get(name).copied().unwrap_or(u16::MAX), *name));
    Ok(tables)
}
