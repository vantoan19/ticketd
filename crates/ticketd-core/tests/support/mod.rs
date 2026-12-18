pub use ticketd_test_support::{fake_source, workspace::worktree_git};

pub mod drive_sim;
pub mod old_workspace;
pub mod s3_live;
#[path = "../../../ticketd-s3/tests/support/s3_sim.rs"]
pub mod s3_sim;
pub mod sync_desks;

// Graph read tests need a dense DAG, independent of the history of each edge.
#[allow(clippy::unwrap_used)]
pub fn connect_all_tickets(path: &std::path::Path, count: usize) {
    let db = rusqlite::Connection::open(path).unwrap();
    db.pragma_update(None, "foreign_keys", true).unwrap();
    let edges = db
        .execute(
            "INSERT INTO dependencies (blocker_id, dependent_id)
             SELECT a.id, b.id FROM tickets a JOIN tickets b ON a.number < b.number",
            [],
        )
        .unwrap();
    assert_eq!(edges, count * (count - 1) / 2);
}
