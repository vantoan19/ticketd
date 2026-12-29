use rusqlite::{Connection, params};
use uuid::Uuid;

use crate::Error;

use super::{API_KEY, Binding, ConnectorFailure, Snapshot};

pub(super) fn linear(db: &Connection) -> Result<Snapshot, Error> {
    // Read the revision, account, tool inventory, destination and reference in
    // a single SQLite snapshot without opening a transaction across service I/O.
    let mut query = db.prepare_cached(
        "SELECT address, field, reference, plain FROM connector_sign_ins WHERE connector = 'linear'",
    )?;
    let mut rows = query.query([])?;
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
            (API_KEY, Some(reference), None) => {
                snapshot.reference =
                    Some(Uuid::parse_str(&reference).map_err(|_| ConnectorFailure::Damaged)?);
            }
            ("binding", None, Some(binding)) => {
                snapshot.binding =
                    Some(serde_json::from_str(&binding).map_err(|_| ConnectorFailure::Damaged)?);
            }
            _ => return Err(ConnectorFailure::Damaged.into()),
        }
    }
    if snapshot.reference.is_some()
        != snapshot
            .binding
            .as_ref()
            .is_some_and(|binding| binding.sign_in.is_some())
        || (snapshot.address.is_some() && snapshot.binding.is_none())
    {
        return Err(ConnectorFailure::Damaged.into());
    }
    Ok(snapshot)
}

pub(super) fn replace_linear(
    db: &Connection,
    address: &str,
    binding: &Binding,
    reference: Option<Uuid>,
) -> Result<(), Error> {
    db.execute(
        "DELETE FROM connector_sign_ins WHERE connector = 'linear'",
        [],
    )?;
    db.execute(
        "INSERT INTO connector_sign_ins (connector, address, field, plain)
         VALUES ('linear', ?1, 'binding', ?2)",
        params![address, serde_json::to_string(binding)?],
    )?;
    if let Some(reference) = reference {
        db.execute(
            "INSERT INTO connector_sign_ins (connector, address, field, reference)
             VALUES ('linear', ?1, ?2, ?3)",
            params![address, API_KEY, reference.to_string()],
        )?;
    }
    Ok(())
}
