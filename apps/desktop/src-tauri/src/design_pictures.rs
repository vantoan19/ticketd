//! Pictures of a Design's screens (ADR 0080). A screen is asked for once, answered
//! from the store on this computer, or drawn in a window nobody sees and then kept.

use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use base64::Engine;
use serde::Serialize;
use tauri::{AppHandle, Manager, Url};
use ticketd_core::{
    ArtifactDesignStatus, ArtifactHtmlSession, DesignDestination, DesignPictureKey,
};
use ticketd_webview_snapshot::{PictureWindow, Shot};
use tokio::sync::{Notify, oneshot};

use crate::{
    BridgeFailure,
    command_dispatch::blocking,
    html_preview::{PreviewHost, PreviewSession},
    open_workspace,
};

/// How long the window stays open with nothing to draw.
const IDLE: Duration = Duration::from_secs(10);
/// A second window helps once this many pictures wait and each is slow to draw.
/// It costs a web process of its own, so it is not there otherwise.
const SECOND_WINDOW_QUEUE: usize = 8;
const SLOW_PICTURE: Duration = Duration::from_millis(200);
const OPEN_VERSIONS: usize = 4;
const WIDTHS: std::ops::RangeInclusive<u32> = 64..=2560;
const LARGEST_VIEWPORT: u32 = 4096;

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub(crate) enum DesignPicture {
    // The url is a `data:` address of the PNG.
    Ready { url: String },
    // There is none yet: ask again later.
    Later,
    // This version or this computer has none to give.
    Unavailable,
}

const PNG_URL: &str = "data:image/png;base64,";

fn ready(png: &[u8]) -> DesignPicture {
    let data = base64::engine::general_purpose::STANDARD.encode(png);
    DesignPicture::Ready {
        url: format!("{PNG_URL}{data}"),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Job {
    artifact: String,
    version: String,
    key: DesignPictureKey,
    destination: DesignDestination,
}

type Answer = oneshot::Sender<DesignPicture>;

/// What waits to be drawn. The picture asked for last is drawn first, since it is
/// the one somebody is looking at now.
#[derive(Default)]
struct Queue {
    waiting: Vec<Job>,
    /// Who waits for each picture, the one being drawn included.
    asked: Vec<((String, DesignPictureKey), Vec<Answer>)>,
    windows: usize,
    closed: bool,
}

impl Queue {
    fn ask(&mut self, job: Job, answer: Answer) {
        let id = (job.version.clone(), job.key.clone());
        if let Some((_, answers)) = self.asked.iter_mut().find(|(asked, _)| *asked == id) {
            answers.push(answer);
            // Not yet being drawn: it moves to the front.
            if let Some(at) = self.waiting.iter().position(|waiting| *waiting == job) {
                self.waiting.remove(at);
                self.waiting.push(job);
            }
            return;
        }
        self.asked.push((id, vec![answer]));
        self.waiting.push(job);
    }

    fn take(&mut self) -> Option<Job> {
        self.waiting.pop()
    }

    /// The number of the window to open beside window `number`, when one would help.
    /// It is the other of the two, since window `number` still has its label.
    fn second_window(&mut self, number: usize, took: Duration) -> Option<usize> {
        let helps =
            self.windows == 1 && self.waiting.len() > SECOND_WINDOW_QUEUE && took > SLOW_PICTURE;
        self.windows += usize::from(helps);
        helps.then_some(1 - number)
    }

    fn answer(&mut self, job: &Job, picture: &DesignPicture) {
        let id = (job.version.clone(), job.key.clone());
        if let Some(at) = self.asked.iter().position(|(asked, _)| *asked == id) {
            for answer in self.asked.swap_remove(at).1 {
                let _ = answer.send(picture.clone());
            }
        }
    }
}

pub(crate) struct Pictures {
    queue: Mutex<Queue>,
    more: Notify,
    previews: PreviewHost,
}

impl Default for Pictures {
    fn default() -> Self {
        Self {
            queue: Mutex::default(),
            more: Notify::new(),
            previews: PreviewHost::for_pictures(),
        }
    }
}

impl Pictures {
    fn queue(&self) -> MutexGuard<'_, Queue> {
        self.queue.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Stops drawing and closes the windows, so they never keep ticketd running.
    pub(crate) fn close(&self) {
        let mut queue = self.queue();
        queue.closed = true;
        queue.waiting.clear();
        queue.asked.clear();
        drop(queue);
        self.more.notify_waiters();
        self.previews.shutdown();
    }
}

/// The screen a version's list names, or its first: what to draw and how large.
fn job(
    status: ArtifactDesignStatus,
    artifact: String,
    version: String,
    screen: Option<&str>,
    width: u32,
    dark: bool,
) -> Option<Job> {
    let ArtifactDesignStatus::Ready { design } = status else {
        return None;
    };
    let (screen, destination) = match screen {
        None => {
            let first = design.screens.first()?;
            (first, first.destination.clone())
        }
        Some(id) => match design.screens.iter().find(|screen| screen.id == id) {
            Some(screen) => (screen, screen.destination.clone()),
            None => {
                let state = design.states.iter().find(|state| state.id == id)?;
                let of = design
                    .screens
                    .iter()
                    .find(|screen| screen.id == state.screen)?;
                (of, state.destination.clone())
            }
        },
    };
    let id = match screen_id(&design, &destination) {
        Some(id) => id,
        None => screen.id.clone(),
    };
    Some(Job {
        artifact,
        version,
        key: DesignPictureKey {
            screen: id,
            viewport: (
                screen.width.clamp(1, LARGEST_VIEWPORT),
                screen.height.clamp(1, LARGEST_VIEWPORT),
            ),
            width: width.clamp(*WIDTHS.start(), *WIDTHS.end()),
            dark,
        },
        destination,
    })
}

/// The ID that names a destination: one picture, however it was asked for.
fn screen_id(design: &ticketd_core::ArtifactDesign, at: &DesignDestination) -> Option<String> {
    let screens = design
        .screens
        .iter()
        .map(|screen| (&screen.id, &screen.destination));
    let states = design
        .states
        .iter()
        .map(|state| (&state.id, &state.destination));
    screens
        .chain(states)
        .find(|(_, destination)| *destination == at)
        .map(|(id, _)| id.clone())
}

fn address(session: &PreviewSession, at: &DesignDestination) -> Option<Url> {
    let mut url = Url::parse(&session.url).ok()?;
    url.path_segments_mut()
        .ok()?
        .clear()
        .push("p")
        .push(&session.token)
        .extend(at.file.split('/'));
    url.set_query((!at.query.is_empty()).then_some(&at.query));
    url.set_fragment((!at.hash.is_empty()).then_some(&at.hash));
    Some(url)
}

/// The picture of one screen of one exact version: now when it is kept, otherwise
/// when it has been drawn.
#[tauri::command]
pub(crate) async fn design_picture(
    app: AppHandle,
    pictures: tauri::State<'_, Pictures>,
    artifact_id: String,
    version_id: String,
    screen: Option<String>,
    width: u32,
    dark: bool,
) -> Result<DesignPicture, BridgeFailure> {
    if !cfg!(any(target_os = "macos", windows)) {
        return Ok(DesignPicture::Unavailable);
    }
    let found = blocking(move || {
        let workspace = open_workspace()?;
        let status = workspace.artifact_design(&artifact_id, Some(&version_id))?;
        let Some(job) = job(
            status,
            artifact_id,
            version_id,
            screen.as_deref(),
            width,
            dark,
        ) else {
            return Ok((None, None));
        };
        let kept = workspace.design_picture(&job.artifact, &job.version, &job.key)?;
        Ok::<_, ticketd_core::Error>((Some(job), kept))
    })
    .await
    .map_err(|_| BridgeFailure::plain("Could not read the Design."))?
    .map_err(BridgeFailure::from)?;
    let job = match found {
        (_, Some(png)) => return Ok(ready(&png)),
        (Some(job), None) => job,
        (None, None) => return Ok(DesignPicture::Unavailable),
    };
    let (answer, drawn) = oneshot::channel();
    let start = {
        let mut queue = pictures.queue();
        if queue.closed {
            return Ok(DesignPicture::Later);
        }
        queue.ask(job, answer);
        let start = queue.windows == 0;
        queue.windows += usize::from(start);
        start
    };
    if start {
        tauri::async_runtime::spawn(draw(app, 0));
    }
    pictures.more.notify_one();
    Ok(drawn.await.unwrap_or(DesignPicture::Later))
}

/// One window's work, until nothing has waited for a while.
async fn draw(app: AppHandle, number: usize) {
    let pictures = app.state::<Pictures>();
    let mut window = None;
    let mut versions: Vec<(String, PreviewSession, Arc<ArtifactHtmlSession>)> = Vec::new();
    loop {
        let job = {
            let mut queue = pictures.queue();
            if queue.closed {
                break;
            }
            queue.take()
        };
        let Some(job) = job else {
            if tokio::time::timeout(IDLE, pictures.more.notified())
                .await
                .is_ok()
            {
                continue;
            }
            let mut queue = pictures.queue();
            if !queue.waiting.is_empty() {
                continue;
            }
            queue.windows -= 1;
            drop(queue);
            close(&pictures.previews, versions);
            return;
        };
        let started = Instant::now();
        if window.is_none() {
            window = PictureWindow::open(&app, &format!("design-pictures-{number}"))
                .inspect_err(|error| tracing::warn!(%error, "could not open the picture window"))
                .ok();
        }
        let picture = match &window {
            Some(window) => take(&pictures.previews, window, &mut versions, &job).await,
            None => DesignPicture::Later,
        };
        let second = {
            let mut queue = pictures.queue();
            queue.answer(&job, &picture);
            queue.second_window(number, started.elapsed())
        };
        if let Some(number) = second {
            tauri::async_runtime::spawn(draw_second(app.clone(), number));
        }
    }
    close(&pictures.previews, versions);
}

/// `draw` cannot spawn itself: its future would contain its own type.
fn draw_second(
    app: AppHandle,
    number: usize,
) -> std::pin::Pin<Box<dyn Future<Output = ()> + Send>> {
    Box::pin(draw(app, number))
}

fn close(
    previews: &PreviewHost,
    versions: Vec<(String, PreviewSession, Arc<ArtifactHtmlSession>)>,
) {
    for (_, session, _) in versions {
        previews.close(&session.token);
    }
}

async fn take(
    previews: &PreviewHost,
    window: &PictureWindow<tauri::Wry>,
    versions: &mut Vec<(String, PreviewSession, Arc<ArtifactHtmlSession>)>,
    job: &Job,
) -> DesignPicture {
    let at = match versions.iter().position(|(id, ..)| *id == job.version) {
        Some(at) => at,
        None => {
            let opened = previews
                .open_for_pictures(open_workspace, job.artifact.clone(), job.version.clone())
                .await;
            let Ok((preview, session)) = opened else {
                return DesignPicture::Unavailable;
            };
            if versions.len() == OPEN_VERSIONS {
                previews.close(&versions.remove(0).1.token);
            }
            versions.push((job.version.clone(), preview, session));
            versions.len() - 1
        }
    };
    let (_, preview, session) = &versions[at];
    // A page that cannot be read would draw as an empty one.
    let readable = {
        let session = Arc::clone(session);
        let file = job.destination.file.clone();
        blocking(move || session.read(&file).map(drop)).await
    };
    if !matches!(readable, Ok(Ok(()))) {
        previews.close(&versions.remove(at).1.token);
        return DesignPicture::Unavailable;
    }
    let Some(url) = address(preview, &job.destination) else {
        return DesignPicture::Unavailable;
    };
    let png = match window
        .picture(&Shot {
            url,
            viewport: job.key.viewport,
            width: job.key.width,
            dark: job.key.dark,
        })
        .await
    {
        Ok(png) => png,
        Err(missed) => {
            tracing::debug!(%missed, "no picture yet");
            return DesignPicture::Later;
        }
    };
    let session = Arc::clone(session);
    let key = job.key.clone();
    let kept = blocking(move || {
        let kept = session.keep_picture(&*open_workspace()?, &key, &png)?;
        Ok::<_, ticketd_core::Error>(kept.then(|| ready(&png)))
    })
    .await;
    match kept {
        Ok(Ok(Some(picture))) => picture,
        _ => {
            previews.close(&versions.remove(at).1.token);
            DesignPicture::Later
        }
    }
}

/// Writes that picture to a file the person chose. `false` when there is none.
#[tauri::command]
pub(crate) async fn save_design_picture(
    app: AppHandle,
    artifact_id: String,
    version_id: String,
    screen: Option<String>,
    width: u32,
    dark: bool,
    destination: String,
) -> Result<bool, BridgeFailure> {
    let pictures = app.state::<Pictures>();
    let picture = design_picture(
        app.clone(),
        pictures,
        artifact_id,
        version_id,
        screen,
        width,
        dark,
    )
    .await?;
    let DesignPicture::Ready { url } = picture else {
        return Ok(false);
    };
    blocking(move || write_picture(&url, destination.as_ref()))
        .await
        .ok()
        .and_then(Result::ok)
        .ok_or_else(|| BridgeFailure::plain("Could not save the picture."))?;
    Ok(true)
}

fn write_picture(url: &str, destination: &Path) -> std::io::Result<()> {
    let png = url
        .strip_prefix(PNG_URL)
        .and_then(|data| base64::engine::general_purpose::STANDARD.decode(data).ok())
        .ok_or(std::io::ErrorKind::InvalidData)?;
    std::fs::write(destination, png)
}

command_family![design_picture, save_design_picture];

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn a_saved_picture_is_the_picture_that_was_drawn() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("Payment.png");

        write_picture(&format!("{PNG_URL}cGF5"), &file).unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), b"pay");

        assert!(write_picture("https://example.com", &file).is_err());
        assert_eq!(std::fs::read(&file).unwrap(), b"pay");
    }

    fn wanted(screen: &str) -> Job {
        Job {
            artifact: "artifact".into(),
            version: "version".into(),
            key: DesignPictureKey {
                screen: screen.into(),
                viewport: (340, 648),
                width: 340,
                dark: false,
            },
            destination: DesignDestination {
                file: "index.html".into(),
                query: String::new(),
                hash: screen.into(),
            },
        }
    }

    #[test]
    fn no_capability_reaches_the_picture_window() {
        // Its pages are a Design's own, so it is named by no capability. Tauri then
        // refuses every command from their loopback address.
        for capability in [
            include_str!("../capabilities/default.json"),
            include_str!("../capabilities/quick-capture.json"),
            include_str!("../capabilities/browser-scratch.json"),
        ] {
            let capability: serde_json::Value = serde_json::from_str(capability).unwrap();
            assert!(capability.get("remote").is_none());
            for named in ["webviews", "windows"] {
                for pattern in capability[named].as_array().into_iter().flatten() {
                    let pattern = pattern.as_str().unwrap();
                    let prefix = pattern.trim_end_matches('*');
                    assert!(!"design-pictures-0".starts_with(prefix), "{pattern}");
                }
            }
        }
        assert!(!crate::command_dispatch::is_trusted_ipc_webview(
            "design-pictures-0"
        ));
    }

    #[test]
    fn a_second_window_never_takes_the_number_of_the_one_still_open() {
        let slow = SLOW_PICTURE * 2;
        // The first window has closed and the one opened beside it is left.
        for open in [0, 1] {
            let mut queue = Queue {
                windows: 1,
                ..Queue::default()
            };
            for screen in 0..=SECOND_WINDOW_QUEUE {
                queue.ask(wanted(&screen.to_string()), oneshot::channel().0);
            }
            assert_eq!(queue.second_window(open, slow), Some(1 - open));
            // There are never more than two.
            assert_eq!(queue.second_window(open, slow), None);
        }
    }

    #[test]
    fn what_was_asked_last_is_drawn_first_and_only_once() {
        let mut queue = Queue::default();
        let (first, mut bag_drawn) = oneshot::channel();
        let (second, _pay_drawn) = oneshot::channel();
        let (again, mut bag_drawn_again) = oneshot::channel();
        queue.ask(wanted("bag"), first);
        queue.ask(wanted("pay"), second);
        queue.ask(wanted("bag"), again);

        let next = queue.take().unwrap();
        assert_eq!(next.key.screen, "bag");
        queue.answer(&next, &DesignPicture::Later);
        assert_eq!(bag_drawn.try_recv(), Ok(DesignPicture::Later));
        assert_eq!(bag_drawn_again.try_recv(), Ok(DesignPicture::Later));
        assert_eq!(queue.take().unwrap().key.screen, "pay");
        assert_eq!(queue.take(), None);
    }
}
