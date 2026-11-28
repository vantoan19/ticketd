use std::collections::BTreeMap;

use serde::Serialize;
use tokio::sync::watch;

use super::RefreshProgress;

/// In-memory activity for saved connections selected by a full refresh.
#[derive(Clone, Default, Serialize)]
pub struct SourceRefreshActivity {
    pub generation: u64,
    /// Advances even when a fast pass starts and finishes between observations.
    pub finished: u64,
    pub connections: BTreeMap<String, Option<RefreshProgress>>,
}

#[derive(Default)]
pub(super) struct RefreshActivity {
    state: watch::Sender<SourceRefreshActivity>,
}

impl RefreshActivity {
    pub(super) fn observe(&self) -> watch::Receiver<SourceRefreshActivity> {
        self.state.subscribe()
    }

    pub(super) fn start(&self, ids: impl Iterator<Item = String>) -> ActiveConnections {
        let connections = ids.map(|id| (id, None)).collect::<BTreeMap<_, _>>();
        let active = !connections.is_empty();
        if active {
            self.state.send_modify(|state| {
                state.connections = connections;
                state.generation += 1;
            });
        }
        ActiveConnections {
            state: self.state.clone(),
            active,
        }
    }
}

pub(super) struct ActiveConnections {
    state: watch::Sender<SourceRefreshActivity>,
    active: bool,
}

impl ActiveConnections {
    pub(super) fn progress_for(
        &self,
        id: String,
    ) -> impl Fn(Option<RefreshProgress>) + Send + Sync + 'static {
        let state = self.state.clone();
        move |progress| {
            state.send_if_modified(|state| {
                let Some(previous) = state.connections.get_mut(&id) else {
                    return false;
                };
                if *previous == progress {
                    return false;
                }
                *previous = progress;
                state.generation += 1;
                true
            });
        }
    }
}

impl Drop for ActiveConnections {
    fn drop(&mut self) {
        if self.active {
            self.state.send_modify(|state| {
                state.connections.clear();
                state.finished += 1;
                state.generation += 1;
            });
        }
    }
}
