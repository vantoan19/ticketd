use std::{fmt::Write as _, path::Path};

use super::table::Export;
use super::*;
use crate::workspace_storage::SCHEMA;

#[test]
fn every_workspace_table_declares_its_export_and_change_token_policy() {
    let actual = Objects::read(&SCHEMA.scratch(FORMAT_VERSION).unwrap()).unwrap();
    let tables = table::current(SCHEMA.storage).unwrap();
    assert_eq!(
        actual.tables,
        tables.keys().map(|name| name.to_string()).collect()
    );
    for (name, table) in tables {
        for event in ["INSERT", "UPDATE", "DELETE"] {
            assert_eq!(
                actual
                    .triggers
                    .contains(&format!("workspace_change_{name}_{event}")),
                table.change_token == ChangeToken::Moves,
                "{name} {event} change-token policy"
            );
        }
        match &table.export {
            Export::Columns(columns, omitted) => {
                let mut classified = BTreeSet::new();
                for column in columns
                    .split(", ")
                    .chain(omitted.iter().map(|(column, reason)| {
                        assert!(
                            !reason.is_empty(),
                            "missing export omission reason for {name}.{column}"
                        );
                        *column
                    }))
                {
                    assert!(
                        classified.insert(format!("{name}.{column}")),
                        "duplicate export policy for {name}.{column}"
                    );
                }
                let prefix = format!("{name}.");
                let present = actual
                    .columns
                    .iter()
                    .filter(|column| column.starts_with(&prefix))
                    .cloned()
                    .collect();
                assert_eq!(classified, present, "{name} export policy");
            }
            Export::Omitted(reason) => assert!(
                !reason.is_empty(),
                "missing export omission reason for {name}"
            ),
        }
    }
}

#[test]
fn the_workspace_field_migration_keeps_old_placements_and_values_dormant_or_private() {
    let mut workspace = SCHEMA.scratch(LAST_NUMBERED_VERSION).unwrap();
    let migrations = named::ordered(table::migrations(SCHEMA.storage)).unwrap();
    let previous = migrations
        .iter()
        .filter(|step| {
            !matches!(
                step.id,
                "fields.workspace-placement"
                    | "fields.project-placement-overrides"
                    | "fields.promotion-sync-fence"
            )
        })
        .map(|step| step.id.to_owned())
        .collect();
    run_migrations(
        SCHEMA.steps,
        &mut workspace,
        (LAST_NUMBERED_VERSION, FORMAT_VERSION),
        &migrations,
        Some(&previous),
        |_, _| Ok(()),
    )
    .unwrap();
    workspace
        .execute_batch(
            "INSERT INTO ticket_fields VALUES ('field-a', 'Area', 'text');
         INSERT INTO project_fields (id, project_id, field_id, on_cards) VALUES
           ('private', 'project-a', 'field-a', 1), ('ownerless', NULL, 'field-a', 0);
         INSERT INTO ticket_field_values VALUES ('ticket-a', 'field-a', '\"Shop\"');",
        )
        .unwrap();

    run_migrations(
        SCHEMA.steps,
        &mut workspace,
        (FORMAT_VERSION, FORMAT_VERSION),
        &migrations,
        None,
        |_, _| Ok(()),
    )
    .unwrap();
    let placements: Vec<(String, Option<String>, bool, bool)> = workspace
        .prepare("SELECT id, project_id, on_cards, workspace FROM project_fields ORDER BY id")
        .unwrap()
        .query_map([], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(
        placements,
        [
            ("ownerless".to_owned(), None, false, false),
            (
                "private".to_owned(),
                Some("project-a".to_owned()),
                true,
                false
            ),
        ]
    );
    let value: String = workspace
        .query_row(
            "SELECT value FROM ticket_field_values WHERE ticket_id = 'ticket-a'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(value, "\"Shop\"");
}

const CREATE_A: named::Migration = named::Migration {
    id: "a.create",
    requires: &[],
    apply: |tx| Ok(tx.execute_batch("CREATE TABLE sample_a (id INTEGER PRIMARY KEY)")?),
    tables: &[Table::exported("sample_a", "id", ChangeToken::Moves)],
};

const CREATE_B: named::Migration = named::Migration {
    id: "b.create",
    requires: &[],
    apply: |tx| Ok(tx.execute_batch("CREATE TABLE sample_b (id INTEGER PRIMARY KEY)")?),
    tables: &[Table::omitted(
        "sample_b",
        "private cache",
        ChangeToken::Unchanged,
    )],
};

const POPULATE: named::Migration = named::Migration {
    id: "a-and-b.populate",
    requires: &["a.create", "b.create"],
    apply: |tx| {
        Ok(tx.execute_batch("INSERT INTO sample_a VALUES (1); INSERT INTO sample_b VALUES (2)")?)
    },
    tables: &[],
};

#[test]
fn independent_named_migrations_converge_and_honor_dependencies() {
    let ordered = named::ordered([&POPULATE, &CREATE_B, &CREATE_A]).unwrap();
    let mut results = Vec::new();
    for first in [&CREATE_A, &CREATE_B] {
        let mut branch = SCHEMA.scratch(LAST_NUMBERED_VERSION).unwrap();
        run_migrations(
            SCHEMA.steps,
            &mut branch,
            (LAST_NUMBERED_VERSION, FORMAT_VERSION),
            &[first],
            None,
            |_, _| Ok(()),
        )
        .unwrap();
        let applied = named::applied(&branch).unwrap();
        assert_eq!(applied, [first.id.to_owned()].into());
        let mut scratch = SCHEMA.scratch(LAST_NUMBERED_VERSION).unwrap();
        run_migrations(
            SCHEMA.steps,
            &mut scratch,
            (LAST_NUMBERED_VERSION, FORMAT_VERSION),
            &ordered,
            Some(&applied),
            |_, _| Ok(()),
        )
        .unwrap();
        assert_eq!(
            Objects::read(&scratch).unwrap(),
            Objects::read(&branch).unwrap()
        );
        for _ in 0..2 {
            run_migrations(
                SCHEMA.steps,
                &mut branch,
                (FORMAT_VERSION, FORMAT_VERSION),
                &ordered,
                None,
                |_, _| Ok(()),
            )
            .unwrap();
        }
        assert_eq!(named::applied(&branch).unwrap().len(), 3);
        let state: (i64, i64, i64) = branch.query_row(
            "SELECT sample_a.id, sample_b.id, workspace_changes.token FROM sample_a, sample_b, workspace_changes", [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        ).unwrap();
        assert_eq!(state, (1, 2, 1));
        results.push(Objects::read(&branch).unwrap());
    }
    assert_eq!(results[0], results[1]);
    assert!(named::ordered([&POPULATE, &CREATE_A]).is_err());
    assert!(named::ordered([&CREATE_A, &CREATE_A]).is_err());
    assert!(named::validate_applied(&ordered, &[POPULATE.id.to_owned()].into()).is_err());
}

/// A build may have stopped after any of them, and the backup made before the next upgrade
/// reads that Workspace as it is.
#[test]
fn a_workspace_can_be_backed_up_after_every_named_migration() {
    let ordered = named::ordered(table::migrations(SCHEMA.storage)).unwrap();
    let mut done = BTreeSet::new();
    let mut connection = SCHEMA
        .scratch_with_migrations(FORMAT_VERSION, Some(&done))
        .unwrap();
    connection
        .pragma_update(None, "foreign_keys", "OFF")
        .unwrap();
    for migration in &ordered {
        done.insert(migration.id.to_owned());
        let transaction = connection.transaction().unwrap();
        named::apply(&transaction, &ordered, Some(&done)).unwrap();
        transaction.commit().unwrap();

        let id = migration.id;
        crate::artifacts::retained_locators(&connection)
            .unwrap_or_else(|error| panic!("backup after {id}: {error}"));
        crate::artifacts::protected_payloads(&connection, "file")
            .unwrap_or_else(|error| panic!("File history after {id}: {error}"));
        crate::artifacts::release::ensure_retained(&connection, "version")
            .unwrap_or_else(|error| panic!("links after {id}: {error}"));
    }
    // An upgraded Workspace reads File history without searching the schema.
    connection
        .prepare(crate::artifacts::PROTECTED_PAYLOADS)
        .unwrap();
}

#[test]
fn failed_named_upgrade_rolls_back_the_epoch_schema_and_the_ledger() {
    let failure = named::Migration {
        id: "a.fail",
        requires: &[CREATE_A.id],
        apply: |tx| {
            Ok(tx.execute_batch(
                "INSERT INTO sample_a VALUES (1); INSERT INTO sample_a VALUES (1)",
            )?)
        },
        tables: &[],
    };
    let mut connection = SCHEMA.scratch(LAST_NUMBERED_VERSION).unwrap();
    let before = Objects::read(&connection).unwrap();
    let ordered = named::ordered([&failure, &CREATE_A]).unwrap();
    let result = run_migrations(
        SCHEMA.steps,
        &mut connection,
        (LAST_NUMBERED_VERSION, FORMAT_VERSION),
        &ordered,
        None,
        |_, _| Ok(()),
    );
    assert!(result.is_err());
    assert_eq!(user_version(&connection).unwrap(), LAST_NUMBERED_VERSION);
    assert_eq!(Objects::read(&connection).unwrap(), before);
}

#[test]
fn the_numbered_ladder_has_no_gaps_and_stays_frozen() {
    let versions: Vec<i64> = SCHEMA.steps.iter().map(|(version, _)| *version).collect();
    let expected: Vec<i64> = (1..=135).collect();
    assert_eq!(versions, expected);
}

#[test]
fn a_step_that_writes_user_version_itself_fails_the_run_and_changes_nothing() {
    let ladder: [(i64, Step); 2] = [
        (1, |tx, _| {
            Ok(tx.execute_batch("CREATE TABLE kept (id INTEGER);")?)
        }),
        // What every step did before the ladder owned the number.
        (2, |tx, _| {
            Ok(tx.execute_batch("CREATE TABLE lost (id INTEGER); PRAGMA user_version = 2;")?)
        }),
    ];
    let mut connection = Connection::open_in_memory().unwrap();
    let error = SCHEMA
        .run(&ladder, &mut connection, 0, 2, |_, _| Ok(()))
        .unwrap_err();
    assert!(error.to_string().contains("step 2"), "{error}");
    // All or nothing: the run was rolled back, step 1 with it.
    assert_eq!(user_version(&connection).unwrap(), 0);
    assert!(Objects::read(&connection).unwrap().tables.is_empty());
}

#[test]
fn the_ladder_stops_at_the_requested_version() {
    for version in [1, 12, 55, 82] {
        let connection = SCHEMA.scratch(version).unwrap();
        assert_eq!(user_version(&connection).unwrap(), version);
    }
    // And a Workspace at a version holds what that version added and nothing later.
    let at_55 = Objects::read(&SCHEMA.scratch(55).unwrap()).unwrap();
    assert!(at_55.tables.contains("attachments"));
    assert!(!at_55.tables.contains("device"));
    assert!(!at_55.columns.contains("tickets.reference"));
    let at_56 = Objects::read(&SCHEMA.scratch(56).unwrap()).unwrap();
    assert!(at_56.tables.contains("device"));
    assert!(at_56.columns.contains("tickets.reference"));
}

#[test]
fn the_legacy_mention_tables_appear_at_the_versions_that_first_wrote_them() {
    // The builds that wrote these versions made `numeric_mentions` at 41 and
    // `activity_graph_numbers`, with its triggers, at 42: a backup saved by one of them
    // is checked against what it had.
    let tables = |version| SCHEMA.objects_at(version).unwrap().tables;
    let triggers = |version| SCHEMA.objects_at(version).unwrap().triggers;
    for version in [35, 40] {
        assert!(!tables(version).contains("numeric_mentions"), "{version}");
        assert!(
            !tables(version).contains("activity_graph_numbers"),
            "{version}"
        );
    }
    assert!(tables(41).contains("numeric_mentions"));
    assert!(!tables(41).contains("activity_graph_numbers"));
    assert!(tables(42).contains("activity_graph_numbers"));
    assert!(triggers(42).contains("activity_graph_numbers_insert"));
    assert!(triggers(42).contains("activity_graph_numbers_delete"));
    assert!(!triggers(41).contains("activity_graph_numbers_insert"));
}

#[test]
fn the_objects_of_a_version_are_the_same_every_time_they_are_asked_for() {
    for version in [1, 41, FORMAT_VERSION] {
        let built = Objects::read(&SCHEMA.scratch(version).unwrap()).unwrap();
        assert_eq!(
            SCHEMA.objects_at(version).unwrap(),
            built,
            "first ask, {version}"
        );
        assert_eq!(
            SCHEMA.objects_at(version).unwrap(),
            built,
            "kept, {version}"
        );
    }
}

#[test]
fn migrating_an_existing_workspace_continues_the_ladder() {
    for version in [40, 124] {
        let mut connection = SCHEMA.scratch(version).unwrap();
        SCHEMA.migrate(&mut connection, version).unwrap();
        assert_eq!(user_version(&connection).unwrap(), FORMAT_VERSION);
        assert_eq!(
            Objects::read(&connection).unwrap(),
            Objects::read(&SCHEMA.scratch(FORMAT_VERSION).unwrap()).unwrap()
        );
    }
}

/// Changing a portable Ticket column can require an upload. The local Type projection
/// may change without a change to the chosen Type that the Ticket file carries.
#[test]
fn the_ticket_upload_mark_compares_ticket_columns_except_the_local_type_projection() {
    let connection = SCHEMA.scratch(FORMAT_VERSION).unwrap();
    let trigger: String = connection
        .query_row(
            "SELECT sql FROM sqlite_master WHERE name = 'sync_capture_tickets_update'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let mut statement = connection
        .prepare("SELECT name FROM pragma_table_info('tickets')")
        .unwrap();
    let columns: Vec<String> = statement
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    for column in columns {
        let compared = trigger.contains(&format!("OLD.\"{column}\" IS NOT NEW.\"{column}\""));
        assert_eq!(
            compared,
            column != "type_id",
            "unexpected sync_capture_tickets_update comparison for tickets.{column}"
        );
    }
}

const LEDGER: &str = "format-ledger.txt";

/// What each format version added and removed, by name: tables, `table.column`s,
/// triggers and unique indexes.
fn ledger() -> String {
    let mut connection = Connection::open_in_memory().unwrap();
    (SCHEMA.register_migration_functions)(&connection).unwrap();
    let mut text = String::from(
        "Workspace format ledger. Generated from the migration ladder in src/format.rs; do not edit.\n\
         \n\
         Each section lists what that format version added (+) and removed (-), by name.\n\
         Types, defaults and data changes are not covered. A diff in the section of a version\n\
         that has already shipped means an old migration step was edited: Workspaces saved by\n\
         that version would no longer validate as backups. Regenerate on purpose with\n\
         TICKETD_UPDATE_FORMAT_LEDGER=1 cargo test -p ticketd-core --lib format::\n",
    );
    let mut previous = Objects::default();
    SCHEMA
        .migrate_to(
            &mut connection,
            0,
            LAST_NUMBERED_VERSION,
            |version, connection| {
                let current = Objects::read(connection)?;
                let _ = write!(text, "\n## {version}\n");
                let mut changed = false;
                for (sign, from, to) in [("+", &previous, &current), ("-", &current, &previous)] {
                    for (kind, before, after) in [
                        ("table", &from.tables, &to.tables),
                        ("column", &from.columns, &to.columns),
                        ("trigger", &from.triggers, &to.triggers),
                        ("view", &from.views, &to.views),
                        ("unique index", &from.unique_indexes, &to.unique_indexes),
                    ] {
                        for name in after.difference(before) {
                            let _ = writeln!(text, "{sign} {kind} {name}");
                            changed = true;
                        }
                    }
                }
                if !changed {
                    text.push_str("(no table, column, trigger or unique index changes)\n");
                }
                previous = current;
                Ok(())
            },
        )
        .unwrap();
    text
}

#[test]
fn the_ledger_matches_the_ladder() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(LEDGER);
    let generated = ledger();
    if std::env::var_os("TICKETD_UPDATE_FORMAT_LEDGER").is_some() {
        std::fs::write(&path, &generated).unwrap();
        return;
    }
    let checked_in = std::fs::read_to_string(&path).unwrap_or_default();
    assert!(
        checked_in == generated,
        "crates/ticketd-core/{LEDGER} differs from what the migration ladder builds. If you added a \
         format version, regenerate it with TICKETD_UPDATE_FORMAT_LEDGER=1 cargo test -p ticketd-core --lib \
         format:: and commit it. If a section of a version that already shipped changed, you edited an \
         old migration step: undo that, and add a new step instead."
    );
}

fn dump_table_rows(connection: &Connection, table: &str) -> Vec<Vec<String>> {
    let mut statement = connection
        .prepare(&format!("SELECT * FROM \"{table}\""))
        .unwrap();
    let columns = statement.column_count();
    statement
        .query_map([], |row| {
            let mut values = Vec::with_capacity(columns);
            for index in 0..columns {
                let value = match row.get_ref(index)? {
                    rusqlite::types::ValueRef::Null => "NULL".to_owned(),
                    rusqlite::types::ValueRef::Integer(n) => format!("I:{n}"),
                    rusqlite::types::ValueRef::Real(f) => format!("R:{f}"),
                    rusqlite::types::ValueRef::Text(bytes) => {
                        format!("T:{}", String::from_utf8_lossy(bytes))
                    }
                    rusqlite::types::ValueRef::Blob(bytes) => format!("B:{}", bytes.len()),
                };
                values.push(value);
            }
            Ok(values)
        })
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

fn assert_template_workspace_matches_ladder(workspace_path: &Path) {
    let ladder = SCHEMA.scratch(FORMAT_VERSION).unwrap();
    let cloned = Connection::open(workspace_path).unwrap();

    assert_eq!(user_version(&cloned).unwrap(), FORMAT_VERSION);
    assert_eq!(
        Objects::read(&cloned).unwrap(),
        Objects::read(&ladder).unwrap(),
        "template-created Workspace schema objects must match a fresh ladder migration"
    );

    let fk_violations: i64 = cloned
        .query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(fk_violations, 0);

    let integrity: String = cloned
        .query_row("PRAGMA integrity_check", [], |r| r.get(0))
        .unwrap();
    assert_eq!(integrity, "ok");

    let objects = Objects::read(&ladder).unwrap();
    for table in &objects.tables {
        if matches!(
            table.as_str(),
            "attachment_workspace" | "chat_workspace_generation"
        ) {
            continue;
        }
        if table == "device" && !cfg!(feature = "test-device-code") {
            let code: String = cloned
                .query_row("SELECT code FROM device WHERE id = 1", [], |r| r.get(0))
                .unwrap();
            assert_eq!(code.len(), 2);
            assert!(code.bytes().all(|b| b.is_ascii_uppercase()));
            continue;
        }
        assert_eq!(
            dump_table_rows(&cloned, table),
            dump_table_rows(&ladder, table),
            "table `{table}` rows differ between ladder migration and template clone; \
             if a new migration seeds non-deterministic values, refresh them in \
             workspace_storage::refresh_cloned_workspace_identity"
        );
    }
}

#[test]
fn empty_workspace_template_matches_ladder_and_refreshes_identity() {
    let dir = tempfile::tempdir().unwrap();
    let first_path = dir.path().join("first.sqlite3");
    let second_path = dir.path().join("second.sqlite3");

    let first = crate::Workspace::open(&first_path).unwrap();
    let second = crate::Workspace::open(&second_path).unwrap();
    drop(first);
    drop(second);

    assert_template_workspace_matches_ladder(&first_path);
    assert_template_workspace_matches_ladder(&second_path);

    let gen_first: String = Connection::open(&first_path)
        .unwrap()
        .query_row(
            "SELECT generation FROM chat_workspace_generation WHERE id = 1",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let gen_second: String = Connection::open(&second_path)
        .unwrap()
        .query_row(
            "SELECT generation FROM chat_workspace_generation WHERE id = 1",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(uuid::Uuid::parse_str(&gen_first).is_ok());
    assert!(uuid::Uuid::parse_str(&gen_second).is_ok());
    assert_ne!(
        gen_first, gen_second,
        "each template-cloned Workspace must receive its own chat_workspace_generation"
    );

    let ws_id_first: String = Connection::open(&first_path)
        .unwrap()
        .query_row(
            "SELECT id FROM attachment_workspace WHERE singleton = 1",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let ws_id_second: String = Connection::open(&second_path)
        .unwrap()
        .query_row(
            "SELECT id FROM attachment_workspace WHERE singleton = 1",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(uuid::Uuid::parse_str(&ws_id_first).is_ok());
    assert!(uuid::Uuid::parse_str(&ws_id_second).is_ok());
    assert_ne!(
        ws_id_first, ws_id_second,
        "each template-cloned Workspace must receive its own attachment_workspace id"
    );
}

#[test]
fn shared_template_file_populates_once_and_clones_identically() {
    let dir = tempfile::tempdir().unwrap();
    let template_path = dir.path().join("nested").join("template.sqlite3");
    assert!(!has_valid_template_header(&template_path).unwrap());

    SCHEMA.ensure_shared_template_file(&template_path).unwrap();
    assert!(has_valid_template_header(&template_path).unwrap());

    // A second call reuses the populated file without failing.
    SCHEMA.ensure_shared_template_file(&template_path).unwrap();

    let first_path = dir.path().join("ws1.sqlite3");
    let second_path = dir.path().join("ws2.sqlite3");
    for path in [&first_path, &second_path] {
        Schema::clone_empty_workspace_from_file(&template_path, path).unwrap();
        crate::workspace_storage::refresh_cloned_workspace_identity(
            path,
            rusqlite::OpenFlags::default(),
        )
        .unwrap();
    }

    assert_template_workspace_matches_ladder(&first_path);
    assert_template_workspace_matches_ladder(&second_path);

    let gen_first: String = Connection::open(&first_path)
        .unwrap()
        .query_row(
            "SELECT generation FROM chat_workspace_generation WHERE id = 1",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let gen_second: String = Connection::open(&second_path)
        .unwrap()
        .query_row(
            "SELECT generation FROM chat_workspace_generation WHERE id = 1",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_ne!(gen_first, gen_second);

    let ws_id_first: String = Connection::open(&first_path)
        .unwrap()
        .query_row(
            "SELECT id FROM attachment_workspace WHERE singleton = 1",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let ws_id_second: String = Connection::open(&second_path)
        .unwrap()
        .query_row(
            "SELECT id FROM attachment_workspace WHERE singleton = 1",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_ne!(ws_id_first, ws_id_second);

    // Objects read from the template file match SCHEMA.scratch(FORMAT_VERSION).
    let template_conn =
        Connection::open_with_flags(&template_path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .unwrap();
    assert_eq!(
        Objects::read(&template_conn).unwrap(),
        Objects::read(&SCHEMA.scratch(FORMAT_VERSION).unwrap()).unwrap()
    );
}

#[test]
fn connector_changes_upgrade_keeps_read_history_and_has_no_service_body_columns() {
    let ordered = named::ordered(table::migrations(SCHEMA.storage)).unwrap();
    let mut applied = BTreeSet::from(["connectors.calls".to_owned()]);
    let mut workspace = SCHEMA
        .scratch_with_migrations(FORMAT_VERSION, Some(&applied))
        .unwrap();
    workspace
        .pragma_update(None, "foreign_keys", "OFF")
        .unwrap();
    workspace
        .execute_batch(
            "INSERT INTO connector_calls (id, connector, tool, kind, chat_id, turn_id,
             state, target, link, started_at, ended_at)
         VALUES ('read-1', 'development', 'read_note', 'read', 'chat', 'turn',
             'made', 'Launch checklist', 'https://fixture.example.test/note', 'start', 'end');",
        )
        .unwrap();

    applied.insert("connectors.changes".to_owned());
    let transaction = workspace.transaction().unwrap();
    named::apply(&transaction, &ordered, Some(&applied)).unwrap();
    transaction.commit().unwrap();

    let projected = workspace
        .query_row(
            "SELECT state, target, link FROM connector_calls WHERE id = 'read-1'",
            [],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                ))
            },
        )
        .unwrap();
    assert_eq!(
        projected,
        (
            "made".into(),
            "Launch checklist".into(),
            "https://fixture.example.test/note".into()
        )
    );
    let schema = Objects::read(&workspace).unwrap();
    assert!(!schema.columns.contains("connector_calls.answer"));
    assert!(!schema.columns.contains("connector_calls.truncated"));
}
