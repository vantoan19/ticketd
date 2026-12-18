use std::{io::Write, path::Path};

use rusqlite::types::ValueRef;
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

    /// Write an export without replacing an existing destination.
    pub fn export_file(&self, path: impl AsRef<Path>) -> Result<(), Error> {
        let data = self.export()?;
        let path = path.as_ref();
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let mut temp = tempfile::NamedTempFile::new_in(parent)
            .map_err(|e| crate::path_error("destination folder", parent, e))?;
        serde_json::to_writer_pretty(&mut temp, &data).map_err(std::io::Error::other)?;
        writeln!(temp)?;
        temp.as_file().sync_all()?;
        temp.persist_noclobber(path)
            .map_err(|error| match error.error.kind() {
                std::io::ErrorKind::AlreadyExists => Error::FileExists(path.to_path_buf()),
                _ => error.error.into(),
            })?;
        Ok(())
    }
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
