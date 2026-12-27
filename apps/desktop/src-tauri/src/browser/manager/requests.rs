//! Questions a Browser tab puts to the person: a site's permission request, and a
//! link that opens another app. Each waits for an answer, belongs to one tab, and
//! ends when the tab navigates or closes.

// The engine hook that raises permission questions exists on macOS and Windows only.
#![cfg_attr(not(any(target_os = "macos", target_os = "windows")), allow(dead_code))]

use std::cell::RefCell;
use std::collections::HashMap;
use std::time::{Duration, Instant};

use tauri::{AppHandle, Manager};
use tauri_plugin_opener::OpenerExt;

use crate::BridgeFailure;

use super::super::external_apps::{BrowserExternalAppAction, external_app_url};
use super::super::site_decisions::{
    BrowserSiteDecision, BrowserSiteDecisionKind, BrowserSitePermission, SiteDecisionStore,
    is_rememberable_origin, site_origin,
};
use super::BrowserManager;
use super::events::{BrowserEvent, emit_browser_event};
use super::model::BrowserOwner;

/// A remembered "always open" link may open an app this often from one tab; a faster
/// page asks instead, so it cannot spray app launches.
const DIRECT_LAUNCH_INTERVAL: Duration = Duration::from_secs(2);

/// Hands one answer to the engine; dropping it unanswered refuses.
pub(super) type PermissionAnswer = Box<dyn FnOnce(bool) + Send>;

pub(super) struct PendingPermission {
    pub(super) tab_id: String,
    pub(super) owner: BrowserOwner,
    pub(super) origin: String,
    /// The permissions the person is asked about.
    pub(super) permissions: Vec<BrowserSitePermission>,
    pub(super) answer: PermissionAnswer,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct PendingExternalApp {
    pub(super) request_id: String,
    pub(super) tab_id: String,
    pub(super) owner: BrowserOwner,
    pub(super) origin: String,
    pub(super) scheme: String,
    pub(super) url: tauri::Url,
}

/// What `end_tab` took out, for the caller to answer and announce without the lock.
#[derive(Default)]
pub(super) struct EndedRequests {
    pub(super) permissions: Vec<(String, PendingPermission)>,
    pub(super) external_app: Option<PendingExternalApp>,
}

/// Open questions, by id. Pure bookkeeping; the manager does the I/O.
#[derive(Default)]
pub(super) struct PendingRequests {
    permissions: HashMap<String, PendingPermission>,
    external_apps: HashMap<String, PendingExternalApp>,
    last_direct_launch: HashMap<String, Instant>,
}

impl PendingRequests {
    pub(super) fn add_permission(&mut self, request_id: String, pending: PendingPermission) {
        self.permissions.insert(request_id, pending);
    }

    pub(super) fn take_permission(&mut self, request_id: &str) -> Option<PendingPermission> {
        self.permissions.remove(request_id)
    }

    /// One question per tab: a newer one replaces, and returns, the older.
    pub(super) fn set_external_app(
        &mut self,
        pending: PendingExternalApp,
    ) -> Option<PendingExternalApp> {
        self.external_apps.insert(pending.tab_id.clone(), pending)
    }

    pub(super) fn take_external_app(&mut self, request_id: &str) -> Option<PendingExternalApp> {
        let tab_id = self
            .external_apps
            .iter()
            .find(|(_, pending)| pending.request_id == request_id)
            .map(|(tab_id, _)| tab_id.clone())?;
        self.external_apps.remove(&tab_id)
    }

    pub(super) fn permission_owner(&self, request_id: &str) -> Option<&BrowserOwner> {
        self.permissions
            .get(request_id)
            .map(|pending| &pending.owner)
    }

    pub(super) fn external_app_owner(&self, request_id: &str) -> Option<&BrowserOwner> {
        self.external_apps
            .values()
            .find(|pending| pending.request_id == request_id)
            .map(|pending| &pending.owner)
    }

    /// Takes every question a tab still has open.
    pub(super) fn end_tab(&mut self, tab_id: &str) -> EndedRequests {
        let ids: Vec<String> = self
            .permissions
            .iter()
            .filter(|(_, pending)| pending.tab_id == tab_id)
            .map(|(id, _)| id.clone())
            .collect();
        let permissions = ids
            .into_iter()
            .filter_map(|id| self.permissions.remove(&id).map(|pending| (id, pending)))
            .collect();
        self.last_direct_launch.remove(tab_id);
        EndedRequests {
            permissions,
            external_app: self.external_apps.remove(tab_id),
        }
    }

    /// Whether a remembered link may open an app now; counts the launch when it may.
    pub(super) fn allow_direct_launch(&mut self, tab_id: &str, now: Instant) -> bool {
        let recent = self
            .last_direct_launch
            .get(tab_id)
            .is_some_and(|at| now.saturating_duration_since(*at) < DIRECT_LAUNCH_INTERVAL);
        if recent {
            return false;
        }
        self.last_direct_launch.insert(tab_id.to_owned(), now);
        true
    }
}

/// Which tab a permission request in flight belongs to.
#[derive(Clone, Debug)]
pub(crate) struct PermissionContext {
    pub(crate) tab_id: String,
    /// Origin of the tab's page when the request began.
    pub(crate) page_origin: Option<String>,
}

thread_local! {
    static PERMISSION_CONTEXT: RefCell<Option<PermissionContext>> = const { RefCell::new(None) };
}

/// Notes the tab for the request the engine is handling on this thread. The engine
/// calls the tab's permission handler and, right after, the deferral hook on the same
/// thread, so the hook finds the tab here. Every request starts with a handler call,
/// which replaces any earlier note.
pub(crate) fn note_permission_context(context: PermissionContext) {
    PERMISSION_CONTEXT.with(|slot| *slot.borrow_mut() = Some(context));
}

pub(crate) fn take_permission_context() -> Option<PermissionContext> {
    PERMISSION_CONTEXT.with(|slot| slot.borrow_mut().take())
}

/// What to do with a permission request once the site is known.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum PermissionVerdict {
    Allow,
    Deny,
    /// Ask about `undecided`; `remember` says whether the answer may be saved.
    Ask {
        origin: String,
        undecided: Vec<BrowserSitePermission>,
        remember: bool,
    },
}

/// Decides a request from remembered answers. A frame from another site than the page
/// is refused: a remembered answer for the page must not pass to an embedded site.
pub(crate) fn decide_permission(
    store: &SiteDecisionStore,
    page_origin: Option<&str>,
    requesting_origin: Option<&str>,
    permissions: &[BrowserSitePermission],
) -> PermissionVerdict {
    let Some(page) = page_origin.and_then(site_origin) else {
        return PermissionVerdict::Deny;
    };
    if let Some(requesting) = requesting_origin
        && site_origin(requesting).as_deref() != Some(page.as_str())
    {
        return PermissionVerdict::Deny;
    }
    if permissions.is_empty() {
        return PermissionVerdict::Deny;
    }
    let remember = is_rememberable_origin(&page);
    let mut undecided = Vec::new();
    for permission in permissions {
        let known = remember
            .then(|| store.get(&page, permission.decision_kind(), None))
            .flatten();
        match known {
            Some(false) => return PermissionVerdict::Deny,
            Some(true) => {}
            None => undecided.push(*permission),
        }
    }
    if undecided.is_empty() {
        PermissionVerdict::Allow
    } else {
        PermissionVerdict::Ask {
            origin: page,
            undecided,
            remember,
        }
    }
}

impl BrowserManager {
    /// Runs `work` on the decisions file, loading it on first use.
    pub(crate) fn with_site_decisions<R>(
        &self,
        app: &AppHandle,
        work: impl FnOnce(&mut SiteDecisionStore) -> R,
    ) -> R {
        let mut slot = self
            .inner
            .site_decisions
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let store = slot.get_or_insert_with(|| match app.path().app_local_data_dir() {
            Ok(dir) => SiteDecisionStore::load(&dir),
            Err(error) => {
                tracing::warn!(%error, "no local data folder; Browser site decisions will not be saved");
                SiteDecisionStore::default()
            }
        });
        work(store)
    }

    pub(crate) fn list_site_decisions(&self, app: &AppHandle) -> Vec<BrowserSiteDecision> {
        self.with_site_decisions(app, |store| store.list())
    }

    pub(crate) fn remove_site_decision(
        &self,
        app: &AppHandle,
        origin: &str,
        kind: BrowserSiteDecisionKind,
        scheme: Option<&str>,
    ) {
        self.with_site_decisions(app, |store| store.remove(origin, kind, scheme));
    }

    pub(super) fn clear_site_decisions(&self, app: &AppHandle) {
        self.with_site_decisions(app, SiteDecisionStore::clear);
    }

    /// A tab's engine asked for permissions the person has not decided for good. Called
    /// from the engine's deferral hook on its own thread; the request stays open until
    /// `answer` runs.
    pub(crate) fn handle_permission_request(
        &self,
        app: &AppHandle,
        context: PermissionContext,
        requesting_origin: Option<String>,
        permissions: Vec<BrowserSitePermission>,
        answer: PermissionAnswer,
    ) {
        let verdict = self.with_site_decisions(app, |store| {
            decide_permission(
                store,
                context.page_origin.as_deref(),
                requesting_origin.as_deref(),
                &permissions,
            )
        });
        let (origin, undecided) = match verdict {
            PermissionVerdict::Allow => return answer(true),
            PermissionVerdict::Deny => return answer(false),
            PermissionVerdict::Ask {
                origin, undecided, ..
            } => (origin, undecided),
        };
        let request_id = uuid::Uuid::new_v4().to_string();
        let owner = {
            let mut state = self.lock_state();
            let Some(tab) = state.tabs.get(&context.tab_id) else {
                drop(state);
                return answer(false);
            };
            let owner = tab.meta.owner.clone();
            state.pending.add_permission(
                request_id.clone(),
                PendingPermission {
                    tab_id: context.tab_id.clone(),
                    owner: owner.clone(),
                    origin: origin.clone(),
                    permissions: undecided.clone(),
                    answer,
                },
            );
            owner
        };
        emit_browser_event(
            app,
            BrowserEvent::PermissionRequested {
                tab_id: context.tab_id,
                owner,
                request_id,
                origin,
                permissions: undecided,
            },
        );
    }

    /// The person's answer to a permission question.
    pub(crate) fn answer_permission(
        &self,
        app: &AppHandle,
        calling_window: &str,
        request_id: &str,
        allow: bool,
    ) -> Result<(), BridgeFailure> {
        let pending = {
            let mut state = self.lock_state();
            if let Some(owner) = state.pending.permission_owner(request_id) {
                owner.require_host_window(calling_window)?;
            }
            state.pending.take_permission(request_id)
        };
        // Already ended by navigation or closing: nothing left to answer.
        let Some(pending) = pending else {
            return Ok(());
        };
        if is_rememberable_origin(&pending.origin) {
            self.with_site_decisions(app, |store| {
                for permission in &pending.permissions {
                    store.set(&pending.origin, permission.decision_kind(), None, allow);
                }
            });
        }
        (pending.answer)(allow);
        emit_browser_event(
            app,
            BrowserEvent::PermissionRequestEnded {
                tab_id: pending.tab_id,
                owner: pending.owner,
                request_id: request_id.to_owned(),
            },
        );
        Ok(())
    }

    /// A tab navigated to a link another app should open: open it, or ask.
    pub(crate) fn request_external_app(&self, app: &AppHandle, tab_id: &str, url: &tauri::Url) {
        let Some(link) = external_app_url(url) else {
            return;
        };
        let scheme = link.scheme().to_ascii_lowercase();
        let (owner, origin, direct) = {
            let mut state = self.lock_state();
            let Some(tab) = state.tabs.get(tab_id) else {
                return;
            };
            let owner = tab.meta.owner.clone();
            let Some(origin) = site_origin(&tab.meta.url) else {
                return;
            };
            let remembered = is_rememberable_origin(&origin)
                && self.with_site_decisions(app, |store| {
                    store.get(&origin, BrowserSiteDecisionKind::ExternalApp, Some(&scheme))
                }) == Some(true);
            let direct = remembered && state.pending.allow_direct_launch(tab_id, Instant::now());
            (owner, origin, direct)
        };
        if direct {
            self.open_external_app(app, &link);
            return;
        }
        let pending = PendingExternalApp {
            request_id: uuid::Uuid::new_v4().to_string(),
            tab_id: tab_id.to_owned(),
            owner: owner.clone(),
            origin: origin.clone(),
            scheme: scheme.clone(),
            url: link.clone(),
        };
        let replaced = self.lock_state().pending.set_external_app(pending.clone());
        if let Some(replaced) = replaced {
            emit_browser_event(
                app,
                BrowserEvent::ExternalAppRequestEnded {
                    tab_id: replaced.tab_id,
                    owner: replaced.owner,
                    request_id: replaced.request_id,
                },
            );
        }
        emit_browser_event(
            app,
            BrowserEvent::ExternalAppRequested {
                tab_id: pending.tab_id,
                owner,
                request_id: pending.request_id,
                origin,
                scheme,
                url: link.to_string(),
            },
        );
    }

    /// The person's answer to "Open another app?".
    pub(crate) fn answer_external_app(
        &self,
        app: &AppHandle,
        calling_window: &str,
        request_id: &str,
        action: BrowserExternalAppAction,
    ) -> Result<(), BridgeFailure> {
        let pending = {
            let mut state = self.lock_state();
            if let Some(owner) = state.pending.external_app_owner(request_id) {
                owner.require_host_window(calling_window)?;
            }
            state.pending.take_external_app(request_id)
        };
        let Some(pending) = pending else {
            return Ok(());
        };
        emit_browser_event(
            app,
            BrowserEvent::ExternalAppRequestEnded {
                tab_id: pending.tab_id.clone(),
                owner: pending.owner.clone(),
                request_id: pending.request_id.clone(),
            },
        );
        match action {
            BrowserExternalAppAction::Cancel => Ok(()),
            BrowserExternalAppAction::Open | BrowserExternalAppAction::Always => {
                if action == BrowserExternalAppAction::Always
                    && is_rememberable_origin(&pending.origin)
                {
                    self.with_site_decisions(app, |store| {
                        store.set(
                            &pending.origin,
                            BrowserSiteDecisionKind::ExternalApp,
                            Some(&pending.scheme),
                            true,
                        );
                    });
                }
                let Some(link) = external_app_url(&pending.url) else {
                    return Err(BridgeFailure::rejected(
                        "That link cannot open another app.",
                    ));
                };
                self.try_open_external_app(app, &link)
            }
        }
    }

    fn try_open_external_app(
        &self,
        app: &AppHandle,
        link: &tauri::Url,
    ) -> Result<(), BridgeFailure> {
        app.opener()
            .open_url(link.as_str(), None::<&str>)
            .map_err(|error| {
                tracing::info!(scheme = link.scheme(), %error, "could not open another app");
                BridgeFailure::plain("Could not open that link in another app.")
            })
    }

    fn open_external_app(&self, app: &AppHandle, link: &tauri::Url) {
        // Best effort for a link the person already allowed; a failure is logged only.
        let _ = self.try_open_external_app(app, link);
    }

    /// Refuses and announces the end of every open question of these tabs.
    pub(super) fn end_tab_requests(&self, tab_ids: &[String]) {
        let ended: Vec<EndedRequests> = {
            let mut state = self.lock_state();
            tab_ids
                .iter()
                .map(|tab_id| state.pending.end_tab(tab_id))
                .collect()
        };
        let Some(app) = self.inner.app.get() else {
            // No tab was ever opened, so nothing can be waiting.
            return;
        };
        for ended in ended {
            for (request_id, pending) in ended.permissions {
                let PendingPermission {
                    tab_id,
                    owner,
                    answer,
                    ..
                } = pending;
                answer(false);
                emit_browser_event(
                    app,
                    BrowserEvent::PermissionRequestEnded {
                        tab_id,
                        owner,
                        request_id,
                    },
                );
            }
            if let Some(external) = ended.external_app {
                emit_browser_event(
                    app,
                    BrowserEvent::ExternalAppRequestEnded {
                        tab_id: external.tab_id,
                        owner: external.owner,
                        request_id: external.request_id,
                    },
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;

    fn owner() -> BrowserOwner {
        BrowserOwner::Chat {
            id: "chat-1".into(),
        }
    }

    fn pending_permission(tab: &str, log: &Arc<Mutex<Vec<bool>>>) -> PendingPermission {
        let log = log.clone();
        PendingPermission {
            tab_id: tab.into(),
            owner: owner(),
            origin: "https://meet.example.com".into(),
            permissions: vec![BrowserSitePermission::Camera],
            answer: Box::new(move |allow| log.lock().unwrap().push(allow)),
        }
    }

    fn external(tab: &str, id: &str, scheme: &str) -> PendingExternalApp {
        PendingExternalApp {
            request_id: id.into(),
            tab_id: tab.into(),
            owner: owner(),
            origin: "https://example.com".into(),
            scheme: scheme.into(),
            url: tauri::Url::parse(&format!("{scheme}://open")).unwrap(),
        }
    }

    #[test]
    fn navigating_or_closing_a_tab_ends_its_questions_and_refuses_permissions() {
        let log = Arc::new(Mutex::new(Vec::new()));
        let mut pending = PendingRequests::default();
        pending.add_permission("p1".into(), pending_permission("tab-1", &log));
        pending.add_permission("p2".into(), pending_permission("tab-1", &log));
        pending.add_permission("p3".into(), pending_permission("tab-2", &log));
        pending.set_external_app(external("tab-1", "e1", "slack"));
        pending.set_external_app(external("tab-2", "e2", "zoommtg"));

        let ended = pending.end_tab("tab-1");
        assert_eq!(ended.permissions.len(), 2);
        assert_eq!(ended.external_app.map(|e| e.request_id), Some("e1".into()));
        for (_, request) in ended.permissions {
            (request.answer)(false);
        }
        assert_eq!(*log.lock().unwrap(), vec![false, false]);

        assert!(pending.take_permission("p3").is_some());
        assert!(pending.take_external_app("e2").is_some());
        assert!(pending.end_tab("tab-1").permissions.is_empty());
    }

    #[test]
    fn an_unanswered_request_that_is_dropped_never_answers_yes() {
        let log = Arc::new(Mutex::new(Vec::new()));
        let mut pending = PendingRequests::default();
        pending.add_permission("p1".into(), pending_permission("tab-1", &log));
        drop(pending);
        assert!(log.lock().unwrap().is_empty());
    }

    #[test]
    fn a_tab_has_one_open_app_question_and_a_newer_one_replaces_it() {
        let mut pending = PendingRequests::default();
        assert_eq!(
            pending.set_external_app(external("tab-1", "e1", "slack")),
            None
        );
        let replaced = pending.set_external_app(external("tab-1", "e2", "zoommtg"));
        assert_eq!(replaced.map(|e| e.request_id), Some("e1".into()));
        assert!(pending.take_external_app("e1").is_none());
        assert_eq!(
            pending.take_external_app("e2").map(|e| e.scheme),
            Some("zoommtg".into())
        );
        assert!(pending.take_external_app("e2").is_none());
    }

    #[test]
    fn an_answered_question_cannot_be_answered_twice() {
        let log = Arc::new(Mutex::new(Vec::new()));
        let mut pending = PendingRequests::default();
        pending.add_permission("p1".into(), pending_permission("tab-1", &log));
        assert!(pending.take_permission("p1").is_some());
        assert!(pending.take_permission("p1").is_none());
    }

    #[test]
    fn remembered_links_open_directly_but_not_in_quick_succession() {
        let mut pending = PendingRequests::default();
        let start = Instant::now();
        assert!(pending.allow_direct_launch("tab-1", start));
        assert!(!pending.allow_direct_launch("tab-1", start + Duration::from_millis(500)));
        assert!(pending.allow_direct_launch("tab-2", start));
        assert!(pending.allow_direct_launch("tab-1", start + DIRECT_LAUNCH_INTERVAL));
    }

    const PAGE: &str = "https://meet.example.com/room";
    const ORIGIN: &str = "https://meet.example.com";

    fn store() -> (tempfile::TempDir, SiteDecisionStore) {
        let dir = tempfile::tempdir().unwrap();
        let store = SiteDecisionStore::load(dir.path());
        (dir, store)
    }

    #[test]
    fn unknown_permissions_ask_and_remembered_ones_apply() {
        let (_dir, mut store) = store();
        let both = [
            BrowserSitePermission::Microphone,
            BrowserSitePermission::Camera,
        ];
        assert_eq!(
            decide_permission(&store, Some(PAGE), Some(ORIGIN), &both),
            PermissionVerdict::Ask {
                origin: ORIGIN.into(),
                undecided: both.to_vec(),
                remember: true
            }
        );

        store.set(ORIGIN, BrowserSiteDecisionKind::Microphone, None, true);
        assert_eq!(
            decide_permission(&store, Some(PAGE), None, &both),
            PermissionVerdict::Ask {
                origin: ORIGIN.into(),
                undecided: vec![BrowserSitePermission::Camera],
                remember: true
            }
        );

        store.set(ORIGIN, BrowserSiteDecisionKind::Camera, None, true);
        assert_eq!(
            decide_permission(&store, Some(PAGE), None, &both),
            PermissionVerdict::Allow
        );

        store.set(ORIGIN, BrowserSiteDecisionKind::Camera, None, false);
        assert_eq!(
            decide_permission(&store, Some(PAGE), None, &both),
            PermissionVerdict::Deny
        );
    }

    #[test]
    fn answers_belong_to_the_site_and_the_permission() {
        let (_dir, mut store) = store();
        store.set(ORIGIN, BrowserSiteDecisionKind::Camera, None, true);
        let location = [BrowserSitePermission::Location];
        assert!(matches!(
            decide_permission(&store, Some(PAGE), None, &location),
            PermissionVerdict::Ask { .. }
        ));
        assert!(matches!(
            decide_permission(
                &store,
                Some("https://other.example.com/"),
                None,
                &[BrowserSitePermission::Camera]
            ),
            PermissionVerdict::Ask { .. }
        ));
    }

    #[test]
    fn a_frame_from_another_site_or_an_unknown_page_is_refused() {
        let (_dir, mut store) = store();
        store.set(ORIGIN, BrowserSiteDecisionKind::Camera, None, true);
        let camera = [BrowserSitePermission::Camera];
        assert_eq!(
            decide_permission(&store, Some(PAGE), Some("https://ads.example.net"), &camera),
            PermissionVerdict::Deny
        );
        assert_eq!(
            decide_permission(&store, None, None, &camera),
            PermissionVerdict::Deny
        );
        assert_eq!(
            decide_permission(&store, Some("about:blank"), None, &camera),
            PermissionVerdict::Deny
        );
        assert_eq!(
            decide_permission(&store, Some(PAGE), None, &[]),
            PermissionVerdict::Deny
        );
    }

    #[test]
    fn a_site_that_can_be_impersonated_is_asked_every_time() {
        let (_dir, mut store) = store();
        store.set(
            "http://example.com",
            BrowserSiteDecisionKind::Camera,
            None,
            true,
        );
        assert_eq!(
            decide_permission(
                &store,
                Some("http://example.com/"),
                None,
                &[BrowserSitePermission::Camera]
            ),
            PermissionVerdict::Ask {
                origin: "http://example.com".into(),
                undecided: vec![BrowserSitePermission::Camera],
                remember: false
            }
        );
    }

    #[test]
    fn the_request_context_is_taken_once() {
        note_permission_context(PermissionContext {
            tab_id: "tab-1".into(),
            page_origin: None,
        });
        assert_eq!(
            take_permission_context().map(|c| c.tab_id),
            Some("tab-1".into())
        );
        assert!(take_permission_context().is_none());
    }
}
