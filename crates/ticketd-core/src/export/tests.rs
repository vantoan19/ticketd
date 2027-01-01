use super::*;
use crate::{BatchOperation, WorkspaceSession};

fn assert_original_bytes(workspace: &Workspace, path: &Path) {
    let mut expected = Vec::new();
    original_export(&mut expected, &workspace.export().unwrap());
    let actual = std::fs::read(path).unwrap();
    assert_eq!(actual, expected);
    assert_eq!(actual.last(), Some(&b'\n'));
}

#[derive(Default)]
struct WriteCount(usize);

impl Write for WriteCount {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0 += usize::from(!bytes.is_empty());
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn file_export_preserves_original_bytes_for_empty_and_mixed_workspaces() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let empty = dir.path().join("empty.json");
    workspace.export_file(&empty).unwrap();
    assert_original_bytes(&workspace, &empty);

    workspace.create_ticket("Café 東京").unwrap();
    workspace
        .create_document(Some("Notes"), "Résumé 🙂\nA \"quote\" and a \\ backslash.")
        .unwrap();
    let mixed = dir.path().join("mixed.json");
    workspace.export_file(&mixed).unwrap();
    assert_original_bytes(&workspace, &mixed);
}

#[test]
fn file_export_preserves_a_destination_created_before_publication() {
    let dir = tempfile::tempdir().unwrap();
    let output = tempfile::tempdir().unwrap();
    let workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let path = output.path().join("workspace.json");

    let error = workspace
        .export_file_with(
            &path,
            |file, data| write_export(file, data),
            |file| {
                file.sync_all()?;
                File::options()
                    .write(true)
                    .create_new(true)
                    .open(&path)?
                    .write_all(b"another export")
            },
        )
        .unwrap_err();

    assert!(matches!(error, Error::FileExists(existing) if existing == path));
    assert_eq!(std::fs::read(&path).unwrap(), b"another export");
    assert_eq!(std::fs::read_dir(output.path()).unwrap().count(), 1);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fault {
    Write,
    Flush,
    Sync,
}

impl Fault {
    fn error(self) -> io::Error {
        io::Error::new(
            io::ErrorKind::StorageFull,
            format!("{self:?} failed: disk full"),
        )
    }
}

struct FaultyWriter<'a> {
    file: &'a mut File,
    fault: Fault,
    wrote_data: bool,
}

impl Write for FaultyWriter<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if self.fault == Fault::Write && self.wrote_data {
            return Err(self.fault.error());
        }
        let written = self.file.write(bytes)?;
        self.wrote_data |= written != 0;
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        if self.fault == Fault::Flush {
            return Err(self.fault.error());
        }
        self.file.flush()
    }
}

#[test]
fn file_export_removes_the_staged_file_on_write_flush_or_sync_failure() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    workspace
        .create_document(Some("Large record"), &"x".repeat(128 * 1024))
        .unwrap();
    let output = tempfile::tempdir().unwrap();
    let path = output.path().join("workspace.json");

    for fault in [Fault::Write, Fault::Flush, Fault::Sync] {
        let error = workspace
            .export_file_with(
                &path,
                |file, data| {
                    write_export(
                        FaultyWriter {
                            file,
                            fault,
                            wrote_data: false,
                        },
                        data,
                    )
                },
                |file| {
                    assert_eq!(fault, Fault::Sync);
                    assert!(file.metadata()?.len() > 128 * 1024);
                    Err(fault.error())
                },
            )
            .unwrap_err();

        assert!(
            matches!(&error, Error::Directory(cause) if cause.kind() == io::ErrorKind::StorageFull),
            "{fault:?}: {error}"
        );
        assert!(
            error
                .to_string()
                .contains(&format!("{fault:?} failed: disk full"))
        );
        assert!(
            std::fs::read_dir(output.path()).unwrap().next().is_none(),
            "{fault:?}"
        );
    }
}

struct CountedWriter<'a> {
    writer: &'a mut File,
    count: &'a mut WriteCount,
}

impl Write for CountedWriter<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let written = self.writer.write(bytes)?;
        self.count.write(&bytes[..written])
    }

    fn flush(&mut self) -> io::Result<()> {
        self.writer.flush()
    }
}

fn original_export(writer: &mut impl Write, snapshot: &Value) {
    serde_json::to_writer_pretty(&mut *writer, snapshot).unwrap();
    writeln!(writer).unwrap();
}

#[test]
fn file_export_batches_writes_without_changing_the_snapshot() {
    let database = tempfile::tempdir().unwrap();
    let database_path = database.path().join("export.sqlite3");
    drop(Workspace::open(&database_path).unwrap());
    let session = WorkspaceSession::for_file(&database_path).unwrap();
    let mut workspace = session.workspace().unwrap();

    for start in (0..1_000).step_by(100) {
        workspace
            .apply_batch(
                (start..start + 100)
                    .map(|index| BatchOperation::Create {
                        name: format!("a{index}"),
                        title: format!("Ticket {index}"),
                        project_id: None,
                    })
                    .collect(),
            )
            .unwrap();
    }

    let output = tempfile::tempdir().unwrap();
    let path = output.path().join("workspace.json");
    let snapshot = workspace.export().unwrap();
    let mut expected = Vec::new();
    original_export(&mut expected, &snapshot);
    let mut baseline = WriteCount::default();
    original_export(&mut baseline, &snapshot);
    let mut measured = WriteCount::default();
    let mut file = File::create(&path).unwrap();
    workspace
        .export_to(CountedWriter {
            writer: &mut file,
            count: &mut measured,
        })
        .unwrap();
    drop(file);

    let actual = std::fs::read(&path).unwrap();
    assert_eq!(actual, expected);
    assert_eq!(actual.last(), Some(&b'\n'));
    // Size the budget by the snapshot and allow one extra write because a
    // serialization fragment can flush the buffer before it is completely full.
    let budget = actual.len().div_ceil(64 * 1024) + 1;
    assert!(
        measured.0 <= budget && budget < baseline.0,
        "{} bytes: {} original writes, {} buffered writes (limit {budget})",
        actual.len(),
        baseline.0,
        measured.0
    );
}
