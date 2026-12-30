#[cfg(test)]
use std::fs::File;
use std::{
    cell::Cell,
    io::{self, BufWriter, Write},
    path::Path,
};

use rusqlite::types::ValueRef;
use serde::ser::{Serialize, SerializeMap, SerializeSeq, Serializer};
use serde_json::{Map, Value};

use crate::{Error, Workspace};

impl Workspace {
    /// Capture all domain records from a single read snapshot.
    pub fn export(&self) -> Result<Value, Error> {
        crate::read_scope::run(&self.connection, |tx| {
            let mut result = Map::new();
            result.insert("format_version".into(), Value::from(3));
            for (table, columns) in crate::workspace_storage::SCHEMA.exported_tables()? {
                let mut statement =
                    tx.prepare(&format!("SELECT {columns} FROM {table} ORDER BY rowid"))?;
                let names: Vec<String> = statement
                    .column_names()
                    .iter()
                    .map(|s| (*s).into())
                    .collect();
                let mut rows = statement
                    .query_map([], |row| {
                        let mut object = Map::new();
                        for (index, name) in names.iter().enumerate() {
                            let value = match row.get_ref(index)? {
                                ValueRef::Null => Value::Null,
                                ValueRef::Integer(value) => Value::from(value),
                                ValueRef::Real(value) => Value::from(value),
                                ValueRef::Text(value) => Value::String(
                                    std::str::from_utf8(value)
                                        .map_err(|e| {
                                            rusqlite::Error::FromSqlConversionFailure(
                                                index,
                                                rusqlite::types::Type::Text,
                                                Box::new(e),
                                            )
                                        })?
                                        .to_owned(),
                                ),
                                ValueRef::Blob(_) => {
                                    return Err(rusqlite::Error::InvalidColumnType(
                                        index,
                                        name.clone(),
                                        rusqlite::types::Type::Blob,
                                    ));
                                }
                            };
                            object.insert(name.clone(), value);
                        }
                        Ok(Value::Object(object))
                    })?
                    .collect::<Result<Vec<_>, _>>()?;
                if table == "chats" {
                    hide_managed_worktree_folders(tx, &mut rows)?;
                }
                result.insert(table.into(), Value::Array(rows));
            }
            Ok(Value::Object(result))
        })
    }

    /// Stream all domain records as pretty-printed JSON from a single read snapshot,
    /// matching `serde_json::to_writer_pretty(&mut writer, &self.export()?)` plus a trailing
    /// newline without materializing an intermediate `serde_json::Value` tree.
    pub fn export_to(&self, writer: impl io::Write) -> Result<(), Error> {
        crate::read_scope::run(&self.connection, |tx| {
            let preserves_order = serde_json_map_preserves_order();
            let mut tables = crate::workspace_storage::SCHEMA.exported_tables()?;
            if !preserves_order {
                tables.sort_unstable_by_key(|(name, _)| *name);
            }
            let mut writer = BufWriter::with_capacity(64 * 1024, writer);
            let error = Cell::new(None);
            let serialize_result = (|| -> Result<(), serde_json::Error> {
                let mut serializer = serde_json::Serializer::pretty(&mut writer);
                let mut map = serializer.serialize_map(Some(tables.len() + 1))?;
                let mut emitted_format_version = false;
                if preserves_order {
                    map.serialize_entry("format_version", &3_i64)?;
                    emitted_format_version = true;
                }
                for (table, columns) in tables {
                    if !emitted_format_version && table > "format_version" {
                        map.serialize_entry("format_version", &3_i64)?;
                        emitted_format_version = true;
                    }
                    map.serialize_entry(
                        table,
                        &TableRows {
                            tx,
                            table,
                            columns,
                            preserves_order,
                            error: &error,
                        },
                    )?;
                }
                if !emitted_format_version {
                    map.serialize_entry("format_version", &3_i64)?;
                }
                serde::ser::SerializeMap::end(map)
            })();
            if let Some(captured) = error.take() {
                return Err(captured);
            }
            if let Err(err) = serialize_result {
                return Err(if err.is_io() {
                    Error::Directory(err.into())
                } else {
                    Error::Serialization(err)
                });
            }
            writeln!(writer)?;
            writer.flush()?;
            Ok(())
        })
    }

    /// Write an export without replacing an existing destination.
    pub fn export_file(&self, path: impl AsRef<Path>) -> Result<(), Error> {
        let path = path.as_ref();
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let mut temp = tempfile::NamedTempFile::new_in(parent)
            .map_err(|e| crate::path_error("destination folder", parent, e))?;
        self.export_to(temp.as_file_mut())?;
        temp.as_file().sync_all()?;
        temp.persist_noclobber(path)
            .map_err(|error| match error.error.kind() {
                io::ErrorKind::AlreadyExists => Error::FileExists(path.to_path_buf()),
                _ => error.error.into(),
            })?;
        Ok(())
    }

    #[cfg(test)]
    fn export_file_with(
        &self,
        path: &Path,
        write: impl FnOnce(&mut File, &Value) -> io::Result<()>,
        sync: impl FnOnce(&File) -> io::Result<()>,
    ) -> Result<(), Error> {
        let data = self.export()?;
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let mut temp = tempfile::NamedTempFile::new_in(parent)
            .map_err(|e| crate::path_error("destination folder", parent, e))?;
        write(temp.as_file_mut(), &data)?;
        sync(temp.as_file())?;
        temp.persist_noclobber(path)
            .map_err(|error| match error.error.kind() {
                io::ErrorKind::AlreadyExists => Error::FileExists(path.to_path_buf()),
                _ => error.error.into(),
            })?;
        Ok(())
    }
}

fn serde_json_map_preserves_order() -> bool {
    let mut probe = Map::new();
    probe.insert("b".into(), Value::Null);
    probe.insert("a".into(), Value::Null);
    probe.keys().next().map(String::as_str) == Some("b")
}

struct TableRows<'a> {
    tx: &'a rusqlite::Connection,
    table: &'static str,
    columns: &'static str,
    preserves_order: bool,
    error: &'a Cell<Option<Error>>,
}

impl Serialize for TableRows<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let worktree_filter = if self.table == "chats" {
            match crate::managed_worktrees::local_worktree_folder_filter(self.tx) {
                Ok(filter) => Some(filter),
                Err(err) => {
                    self.error.set(Some(err));
                    return Err(serde::ser::Error::custom("export failed"));
                }
            }
        } else {
            None
        };
        let hide_execution_folder = worktree_filter
            .as_ref()
            .map(|filter| filter as &dyn Fn(&Path) -> bool);
        let mut statement = match self.tx.prepare(&format!(
            "SELECT {} FROM {} ORDER BY rowid",
            self.columns, self.table
        )) {
            Ok(statement) => statement,
            Err(err) => {
                self.error.set(Some(err.into()));
                return Err(serde::ser::Error::custom("export failed"));
            }
        };
        let mut ordered_columns: Vec<(usize, String)> = statement
            .column_names()
            .iter()
            .enumerate()
            .map(|(index, name)| (index, (*name).to_owned()))
            .collect();
        if !self.preserves_order {
            ordered_columns.sort_by(|a, b| a.1.cmp(&b.1));
        }
        let execution_folder_index = (self.table == "chats")
            .then(|| {
                ordered_columns
                    .iter()
                    .find(|(_, name)| name == "execution_folder")
                    .map(|(index, _)| *index)
            })
            .flatten();
        let mut rows = match statement.query([]) {
            Ok(rows) => rows,
            Err(err) => {
                self.error.set(Some(err.into()));
                return Err(serde::ser::Error::custom("export failed"));
            }
        };
        let mut seq = serializer.serialize_seq(None)?;
        loop {
            let row = match rows.next() {
                Ok(Some(row)) => row,
                Ok(None) => break,
                Err(err) => {
                    self.error.set(Some(err.into()));
                    return Err(serde::ser::Error::custom("export failed"));
                }
            };
            seq.serialize_element(&RowObject {
                row,
                columns: &ordered_columns,
                execution_folder_index,
                hide_execution_folder,
                error: self.error,
            })?;
        }
        seq.end()
    }
}

struct RowObject<'a, 'stmt> {
    row: &'a rusqlite::Row<'stmt>,
    columns: &'a [(usize, String)],
    execution_folder_index: Option<usize>,
    hide_execution_folder: Option<&'a dyn Fn(&Path) -> bool>,
    error: &'a Cell<Option<Error>>,
}

impl Serialize for RowObject<'_, '_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(self.columns.len()))?;
        for (index, name) in self.columns {
            let value = match self.row.get_ref(*index) {
                Ok(value) => value,
                Err(err) => {
                    self.error.set(Some(err.into()));
                    return Err(serde::ser::Error::custom("export failed"));
                }
            };
            match value {
                ValueRef::Null => map.serialize_entry(name, &())?,
                ValueRef::Integer(value) => map.serialize_entry(name, &value)?,
                ValueRef::Real(value) => map.serialize_entry(name, &value)?,
                ValueRef::Text(bytes) => {
                    let text = match std::str::from_utf8(bytes) {
                        Ok(text) => text,
                        Err(err) => {
                            self.error.set(Some(
                                rusqlite::Error::FromSqlConversionFailure(
                                    *index,
                                    rusqlite::types::Type::Text,
                                    Box::new(err),
                                )
                                .into(),
                            ));
                            return Err(serde::ser::Error::custom("export failed"));
                        }
                    };
                    if self.execution_folder_index == Some(*index)
                        && self
                            .hide_execution_folder
                            .is_some_and(|is_worktree| is_worktree(Path::new(text)))
                    {
                        map.serialize_entry(name, &())?;
                    } else {
                        map.serialize_entry(name, text)?;
                    }
                }
                ValueRef::Blob(_) => {
                    self.error.set(Some(
                        rusqlite::Error::InvalidColumnType(
                            *index,
                            name.clone(),
                            rusqlite::types::Type::Blob,
                        )
                        .into(),
                    ));
                    return Err(serde::ser::Error::custom("export failed"));
                }
            }
        }
        map.end()
    }
}

#[cfg(test)]
fn write_export(writer: impl Write, data: &Value) -> io::Result<()> {
    let mut writer = BufWriter::with_capacity(64 * 1024, writer);
    serde_json::to_writer_pretty(&mut writer, data)?;
    writeln!(writer)?;
    writer.flush()
}

fn hide_managed_worktree_folders(
    connection: &rusqlite::Connection,
    chats: &mut [Value],
) -> Result<(), Error> {
    let is_worktree_folder = crate::managed_worktrees::local_worktree_folder_filter(connection)?;
    for chat in chats {
        if chat["execution_folder"]
            .as_str()
            .is_some_and(|folder| is_worktree_folder(Path::new(folder)))
        {
            chat["execution_folder"] = Value::Null;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
