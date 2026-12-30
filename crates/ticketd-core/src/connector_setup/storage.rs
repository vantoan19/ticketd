use rusqlite::{Connection, params};
use uuid::Uuid;

use crate::Error;

use super::{API_KEY, BROWSER_GRANT, Binding, ConnectorFailure, ConnectorId, Snapshot};

const PROGRAM_KEY: &str = "program-key:";

pub(super) fn read(db: &Connection, id: &ConnectorId) -> Result<Snapshot, Error> {
    read_saved(db, id.as_str())
}

pub(crate) fn validate_saved(db: &Connection) -> Result<(), Error> {
    let mut statement = db.prepare("SELECT DISTINCT connector FROM connector_sign_ins")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        read_saved(db, &row.get::<_, String>(0)?)?;
    }
    Ok(())
}

fn read_saved(db: &Connection, connector: &str) -> Result<Snapshot, Error> {
    // Read the revision, account, tool inventory, destination and reference in
    // a single SQLite snapshot without opening a transaction across service I/O.
    let mut query = db.prepare_cached(
        "SELECT address, field, reference, plain FROM connector_sign_ins WHERE connector = ?1",
    )?;
    let mut rows = query.query([connector])?;
    let mut snapshot = Snapshot::default();
    while let Some(row) = rows.next()? {
        let address: String = row.get(0)?;
        let field: String = row.get(1)?;
        let reference: Option<String> = row.get(2)?;
        let plain: Option<String> = row.get(3)?;
        if snapshot
            .address
            .as_ref()
            .is_some_and(|saved| saved != &address)
        {
            return Err(ConnectorFailure::Damaged.into());
        }
        snapshot.address = Some(address);
        match (field.as_str(), reference, plain) {
            (field @ (API_KEY | BROWSER_GRANT), Some(reference), None)
                if snapshot.reference.is_none() =>
            {
                snapshot.browser = field == BROWSER_GRANT;
                snapshot.reference =
                    Some(Uuid::parse_str(&reference).map_err(|_| ConnectorFailure::Damaged)?);
            }
            ("binding", None, Some(binding)) => {
                snapshot.binding =
                    Some(serde_json::from_str(&binding).map_err(|_| ConnectorFailure::Damaged)?);
            }
            ("program", None, Some(program)) => {
                snapshot.program =
                    Some(serde_json::from_str(&program).map_err(|_| ConnectorFailure::Damaged)?);
            }
            (field, Some(reference), None) if field.starts_with(PROGRAM_KEY) => {
                snapshot.program_keys.insert(
                    field[PROGRAM_KEY.len()..].to_owned(),
                    Uuid::parse_str(&reference).map_err(|_| ConnectorFailure::Damaged)?,
                );
            }
            _ => return Err(ConnectorFailure::Damaged.into()),
        }
    }
    if let Some(binding) = &snapshot.binding {
        let consistent = match (&binding.sign_in, &binding.browser_tools, snapshot.reference) {
            (Some(_), None, Some(_)) => !snapshot.browser,
            (None, Some(_), Some(_)) => snapshot.browser,
            (None, None, None) => true,
            _ => false,
        };
        let folder_consistent = binding.folder.as_ref().is_none_or(|_| {
            connector.starts_with("plugin:")
                && binding.sign_in.is_none()
                && binding.browser_tools.is_none()
                && binding.browser_account.is_none()
                && (!snapshot.browser || snapshot.reference.is_some())
        });
        if !(folder_consistent && (consistent || binding.folder.is_some()))
            || binding.browser_account.is_some() && !snapshot.browser
        {
            return Err(ConnectorFailure::Damaged.into());
        }
    } else if snapshot.address.is_some() {
        return Err(ConnectorFailure::Damaged.into());
    }
    if snapshot.program.is_some() {
        if snapshot.reference.is_some()
            || snapshot
                .binding
                .as_ref()
                .is_none_or(|binding| binding.folder.is_none())
        {
            return Err(ConnectorFailure::Damaged.into());
        }
    } else if !snapshot.program_keys.is_empty() {
        return Err(ConnectorFailure::Damaged.into());
    }
    Ok(snapshot)
}

pub(super) fn replace(
    db: &Connection,
    id: &ConnectorId,
    address: &str,
    binding: &Binding,
    reference: Option<(&str, Uuid)>,
) -> Result<(), Error> {
    crate::dispatch::before_authority_change(db)?;
    db.execute(
        "DELETE FROM connector_sign_ins WHERE connector = ?1",
        [id.as_str()],
    )?;
    db.execute(
        "INSERT INTO connector_sign_ins (connector, address, field, plain)
         VALUES (?1, ?2, 'binding', ?3)",
        params![id.as_str(), address, serde_json::to_string(binding)?],
    )?;
    if let Some((field, reference)) = reference {
        db.execute(
            "INSERT INTO connector_sign_ins (connector, address, field, reference)
             VALUES (?1, ?2, ?3, ?4)",
            params![id.as_str(), address, field, reference.to_string()],
        )?;
    }
    Ok(())
}

pub(super) fn record_refusal(
    db: &Connection,
    id: &ConnectorId,
    binding: &Binding,
) -> Result<(), Error> {
    crate::dispatch::before_authority_change(db)?;
    db.execute(
        "UPDATE connector_sign_ins SET plain = ?1 WHERE connector = ?2 AND field = 'binding'",
        params![serde_json::to_string(binding)?, id.as_str()],
    )?;
    Ok(())
}

pub(super) fn replace_program(
    db: &Connection,
    id: &ConnectorId,
    address: &str,
    binding: &Binding,
    program: &super::program::ProgramBinding,
    references: &crate::keys::References,
) -> Result<(), Error> {
    replace(db, id, address, binding, None)?;
    db.execute(
        "INSERT INTO connector_sign_ins (connector, address, field, plain) VALUES (?1, ?2, 'program', ?3)",
        params![id.as_str(), address, serde_json::to_string(program)?],
    )?;
    let mut insert = db.prepare_cached(
        "INSERT INTO connector_sign_ins (connector, address, field, reference) VALUES (?1, ?2, ?3, ?4)",
    )?;
    for (field, reference) in references {
        insert.execute(params![
            id.as_str(),
            address,
            format!("{PROGRAM_KEY}{field}"),
            reference.to_string()
        ])?;
    }
    Ok(())
}

impl Snapshot {
    pub(super) fn credential_reference(&self) -> Option<(&'static str, Uuid)> {
        let field = if self.browser { BROWSER_GRANT } else { API_KEY };
        self.reference.map(|reference| (field, reference))
    }

    pub(super) fn into_references(self) -> Vec<Uuid> {
        self.reference
            .into_iter()
            .chain(self.program_keys.into_values())
            .collect()
    }
}

pub(crate) fn has_plugin_binding(db: &Connection, connector: &str) -> Result<bool, Error> {
    if !connector.starts_with("plugin:") {
        return Ok(true);
    }
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM connector_sign_ins WHERE connector = ?1 AND field = 'binding'
            AND json_type(plain, '$.folder') = 'array')",
        [connector],
        |row| row.get(0),
    )?)
}

pub(crate) fn remove_plugin_sign_ins(db: &Connection, prefix: &str) -> Result<Vec<Uuid>, Error> {
    let mut statement = db.prepare(
        "SELECT DISTINCT reference FROM connector_sign_ins
         WHERE instr(connector, ?1) = 1 AND reference IS NOT NULL",
    )?;
    let references = statement
        .query_map([prefix], |row| row.get::<_, String>(0))?
        .map(|reference| Uuid::parse_str(&reference?).map_err(|_| ConnectorFailure::Damaged.into()))
        .collect::<Result<_, Error>>()?;
    crate::dispatch::before_authority_change(db)?;
    db.execute(
        "DELETE FROM connector_sign_ins WHERE instr(connector, ?1) = 1",
        [prefix],
    )?;
    db.execute(
        "DELETE FROM connector_tool_settings WHERE instr(connector, ?1) = 1",
        [prefix],
    )?;
    Ok(references)
}
