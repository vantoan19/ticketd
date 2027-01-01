//! Pictures of work an Agent has not saved yet (ADR 0080): drawn by the picture window
//! from what was handed over, read through the same check as `design look` reads it,
//! and held in memory only.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use tauri::{AppHandle, Manager};
use ticketd_core::{
    ArtifactAttemptHtmlSession, ArtifactDesignStatus, DesignPictureKey, Error, Workspace,
};
use ticketd_webview_snapshot::{Missed, PictureWindow, Shot};
use tokio::sync::oneshot;

use crate::{
    BridgeFailure,
    command_dispatch::blocking,
    design_pictures::{DesignPicture, Job, Pictures, add_work, address, job, ready},
    html_preview::{PreviewHost, PreviewSession},
    open_workspace,
};

/// What held pictures may take of memory. Those used longest ago go first.
const HELD_BYTES: usize = 64 * 1024 * 1024;
/// How many pieces of work one window keeps open.
const OPEN_WORK: usize = 2;

/// What makes a job one of unfinished work.
#[derive(Debug, Clone)]
pub(crate) struct Draft {
    pub(crate) attempt: String,
    /// When it was asked for. Only work opened after that holds what was asked.
    asked: u64,
}

impl PartialEq for Draft {
    fn eq(&self, other: &Self) -> bool {
        self.attempt == other.attempt
    }
}

impl Eq for Draft {}

struct Held {
    id: (String, DesignPictureKey),
    png: Vec<u8>,
    /// Says whether the picture may still be shown.
    session: Arc<ArtifactAttemptHtmlSession>,
}

#[derive(Default, Clone)]
pub(crate) struct Drafts(Arc<Memory>);

impl std::ops::Deref for Drafts {
    type Target = Memory;
    fn deref(&self) -> &Memory {
        &self.0
    }
}

#[derive(Default)]
pub(crate) struct Memory {
    held: Mutex<VecDeque<Held>>,
    clock: AtomicU64,
}

impl Memory {
    fn tick(&self) -> u64 {
        self.clock.fetch_add(1, Ordering::Relaxed)
    }

    fn held(&self) -> MutexGuard<'_, VecDeque<Held>> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn get(&self, job: &Job) -> Option<(Vec<u8>, Arc<ArtifactAttemptHtmlSession>)> {
        let mut held = self.held();
        let at = held
            .iter()
            .position(|each| each.id.0 == job.version && each.id.1 == job.key)?;
        let used = held.remove(at)?;
        let found = (used.png.clone(), Arc::clone(&used.session));
        held.push_back(used);
        Some(found)
    }

    fn put(&self, job: &Job, png: &[u8], session: Arc<ArtifactAttemptHtmlSession>) {
        let mut held = self.held();
        held.retain(|each| each.id.0 != job.version || each.id.1 != job.key);
        held.push_back(Held {
            id: (job.version.clone(), job.key.clone()),
            png: png.to_vec(),
            session,
        });
        let mut total: usize = held.iter().map(|each| each.png.len()).sum();
        while total > HELD_BYTES {
            let Some(oldest) = held.pop_front() else {
                break;
            };
            total -= oldest.png.len();
        }
    }

    pub(crate) fn clear(&self) {
        self.held().clear();
    }
}

/// What a screen gets whose held work no longer shows it: a removed File is gone for
/// good, anything else is asked for again.
fn no_longer(session: &ArtifactAttemptHtmlSession, workspace: &Workspace) -> DesignPicture {
    if session.lost_a_file(workspace) {
        DesignPicture::Unavailable
    } else {
        DesignPicture::Later
    }
}

/// The picture of one screen of unfinished work. `contents` names the screen's own
/// Files, so the picture is drawn again only when they change.
#[tauri::command]
pub(crate) async fn design_draft_picture(
    app: AppHandle,
    attempt_id: String,
    contents: String,
    screen: String,
    width: u32,
    dark: bool,
) -> Result<DesignPicture, BridgeFailure> {
    if !cfg!(any(target_os = "macos", windows)) {
        return Ok(DesignPicture::Unsupported);
    }
    let attempt = attempt_id.clone();
    let design =
        blocking(move || Ok::<_, Error>(open_workspace()?.artifact_attempt(&attempt)?.design))
            .await
            .map_err(|_| BridgeFailure::plain("Could not read the Design."))?;
    // Work that has just become a version is not read any more.
    let Ok(Some(design)) = design else {
        return Ok(DesignPicture::Later);
    };
    let Some(mut wanted) = job(
        ArtifactDesignStatus::Ready { design },
        None,
        attempt_id.clone(),
        format!("draft/{attempt_id}/{contents}"),
        Some(&screen),
        width,
        dark,
    ) else {
        return Ok(DesignPicture::Unavailable);
    };
    let pictures = app.state::<Pictures>();
    wanted.draft = Some(Draft {
        attempt: attempt_id,
        asked: pictures.drafts.tick(),
    });
    if let Some(instead) = pictures.given_up(&wanted) {
        return Ok(instead);
    }
    if let Some((png, session)) = pictures.drafts.get(&wanted) {
        return blocking(move || {
            let workspace = open_workspace()?;
            Ok::<_, Error>(
                match session.while_unchanged(&workspace, || ready(&png, None))? {
                    Some(picture) => picture,
                    None => no_longer(&session, &workspace),
                },
            )
        })
        .await
        .map_err(|_| BridgeFailure::plain("Could not read the Design."))?
        .or(Ok(DesignPicture::Later));
    }
    let (answer, drawn) = oneshot::channel();
    if !add_work(&app, |queue| queue.ask(wanted, answer)) {
        return Ok(DesignPicture::Later);
    }
    Ok(drawn.await.unwrap_or(DesignPicture::Later))
}

/// The work one window has open.
#[derive(Default)]
pub(crate) struct DraftViews {
    open: Vec<(String, u64, PreviewSession, Arc<ArtifactAttemptHtmlSession>)>,
}

impl DraftViews {
    pub(crate) fn close(&mut self, previews: &PreviewHost) {
        for (_, _, preview, _) in self.open.drain(..) {
            previews.close(&preview.token);
        }
    }

    /// The work as it was at least when the job was asked for.
    async fn of(
        &mut self,
        pictures: &Pictures,
        draft: &Draft,
    ) -> Option<&(String, u64, PreviewSession, Arc<ArtifactAttemptHtmlSession>)> {
        let previews = &pictures.previews;
        if let Some(at) = self.open.iter().position(|(id, ..)| *id == draft.attempt) {
            if self.open[at].1 > draft.asked {
                return self.open.get(at);
            }
            previews.close(&self.open.remove(at).2.token);
        }
        let opened = pictures.drafts.tick();
        let (preview, session) = previews
            .open_attempt_for_pictures(open_workspace, draft.attempt.clone())
            .await
            .ok()?;
        if self.open.len() == OPEN_WORK {
            previews.close(&self.open.remove(0).2.token);
        }
        self.open
            .push((draft.attempt.clone(), opened, preview, session));
        self.open.last()
    }

    /// Draws one screen of unfinished work and holds the picture.
    pub(crate) async fn take(
        &mut self,
        pictures: &Pictures,
        window: &PictureWindow<tauri::Wry>,
        job: &Job,
        draft: &Draft,
    ) -> Result<DesignPicture, Missed> {
        let previews = &pictures.previews;
        let Some((_, _, preview, session)) = self.of(pictures, draft).await else {
            return Ok(DesignPicture::Later);
        };
        let file = job.destination.file.clone();
        let unreadable = {
            let (session, file) = (Arc::clone(session), file);
            blocking(move || {
                let workspace = open_workspace()?;
                Ok::<_, Error>(match session.read(&workspace, &file) {
                    Ok(_) => None,
                    Err(_) if session.awaits(&workspace, &file) => Some(DesignPicture::Absent),
                    Err(_) => Some(no_longer(&session, &workspace)),
                })
            })
            .await
        };
        match unreadable {
            Ok(Ok(None)) => {}
            Ok(Ok(Some(instead))) => return Ok(instead),
            _ => return Ok(DesignPicture::Later),
        }
        let Some(url) = address(preview, &job.destination) else {
            return Ok(DesignPicture::Unavailable);
        };
        previews.begin_draw(&preview.token);
        let png = window
            .picture(&Shot {
                url,
                viewport: job.key.viewport,
                width: job.key.width,
                dark: job.key.dark,
                read: None,
            })
            .await?;
        // As a version's picture: neither an error page, which is missed, nor a page
        // without a File that has not arrived.
        let lacked = previews.take_missing(&preview.token);
        let served = previews.document_served(&preview.token);
        if !served {
            return Err(Missed::Refused);
        }
        let (session, wanted) = (Arc::clone(session), job.clone());
        let held = pictures.drafts.clone();
        let picture = blocking(move || {
            let workspace = open_workspace()?;
            if lacked.iter().any(|path| session.awaits(&workspace, path)) {
                return Ok(DesignPicture::Later);
            }
            // Held only under the writer lock that File removal takes.
            let kept = session.while_unchanged(&workspace, || {
                held.put(&wanted, &png, Arc::clone(&session));
                ready(&png, None)
            })?;
            Ok::<_, Error>(kept.unwrap_or_else(|| no_longer(&session, &workspace)))
        })
        .await;
        Ok(picture
            .ok()
            .and_then(Result::ok)
            .unwrap_or(DesignPicture::Later))
    }
}

command_family![design_draft_picture];
