use std::collections::BTreeMap;

use serde::Serialize;
use tokio::sync::watch;

use super::{GITHUB_INTEGRATION, RefreshProgress, github_integration::GithubRefreshJob};

/// In-memory activity for saved connections selected by a full refresh.
#[derive(Clone, Default, Serialize)]
pub struct SourceRefreshActivity {
    pub generation: u64,
    /// Advances even when a fast pass starts and finishes between observations.
    pub finished: u64,
    pub connections: BTreeMap<String, Option<RefreshProgress>>,
}

impl SourceRefreshActivity {
    /// Presents GitHub's repository and tracked-ticket jobs as one integration.
    pub fn for_client(mut self) -> Self {
        let mut github: Option<Option<RefreshProgress>> = None;
        self.connections.retain(|id, progress| {
            if GithubRefreshJob::parse(id).is_none() {
                return true;
            }
            let combined = github.get_or_insert(None);
            *combined = match (*combined, *progress) {
                (Some(previous), Some(next)) => Some(RefreshProgress {
                    completed: previous.completed.saturating_add(next.completed),
                    total: previous
                        .total
                        .zip(next.total)
                        .map(|(a, b)| a.saturating_add(b)),
                }),
                (previous, next) => previous.or(next),
            };
            false
        });
        if let Some(progress) = github {
            self.connections.insert(GITHUB_INTEGRATION.into(), progress);
        }
        self
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clients_see_one_github_integration_instead_of_internal_refresh_jobs() {
        let mut activity = SourceRefreshActivity {
            generation: 5,
            finished: 2,
            connections: BTreeMap::from([
                ("github:github.com/o/r".into(), None),
                ("github-tracked:github.com/o/t".into(), None),
                ("linear".into(), None),
            ]),
        };

        assert_eq!(
            activity.clone().for_client().connections,
            BTreeMap::from([("github".into(), None), ("linear".into(), None)])
        );

        activity.connections.insert(
            "github:github.com/o/r".into(),
            Some(RefreshProgress {
                completed: 2,
                total: Some(3),
            }),
        );
        activity.connections.insert(
            "github-tracked:github.com/o/t".into(),
            Some(RefreshProgress {
                completed: 4,
                total: Some(7),
            }),
        );
        let public = activity.for_client();
        assert_eq!((public.generation, public.finished), (5, 2));
        assert_eq!(
            public.connections,
            BTreeMap::from([
                (
                    "github".into(),
                    Some(RefreshProgress {
                        completed: 6,
                        total: Some(10),
                    })
                ),
                ("linear".into(), None),
            ])
        );
    }
}
