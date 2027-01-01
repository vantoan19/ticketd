use rusqlite::Connection;
use ticketd_core::Workspace;

#[test]
fn opening_a_workspace_adds_empty_ticket_type_storage() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    let ticket = workspace.create_ticket("Untyped").unwrap();

    let connection = Connection::open(path).unwrap();
    let stored = connection
        .query_row(
            "SELECT chosen_type, type_id FROM tickets WHERE id = ?1",
            [&ticket.id],
            |row| {
                Ok((
                    row.get::<_, Option<String>>(0)?,
                    row.get::<_, Option<String>>(1)?,
                ))
            },
        )
        .unwrap();
    assert_eq!(stored, (None, None));
    let count: u32 = connection
        .query_row("SELECT COUNT(*) FROM ticket_types", [], |row| row.get(0))
        .unwrap();
    assert_eq!(count, 0);
}
