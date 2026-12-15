// Exposed so fake_source.rs (also included from lib unit tests with `use crate as ticketd_core`)
// can resolve `super::ticketd_core` identically from both compilation units.
#[allow(clippy::single_component_path_imports)]
use ticketd_core;

pub mod drive_sim;
pub mod fake_source;
pub mod old_workspace;
pub mod s3_live;
#[path = "../../../ticketd-s3/tests/support/s3_sim.rs"]
pub mod s3_sim;
pub mod sync_desks;
pub mod worktree_git;
