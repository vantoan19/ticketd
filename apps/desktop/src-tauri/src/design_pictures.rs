//! Pictures of a Design's screens (ADR 0080). A screen is asked for once, answered
//! from the store on this computer, or drawn in a window nobody sees and then kept.
//! What an Agent looks at is drawn by the same windows, after what a person waits for.

use std::collections::{HashMap, VecDeque};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use base64::Engine;
use serde::Serialize;
use tauri::{AppHandle, Manager, Url};
use ticketd_core::{
    ArtifactDesignStatus, ArtifactHtmlSession, DesignDestination, DesignPictureKey, Error,
    Workspace,
};
use ticketd_webview_snapshot::{Looked, Missed, PictureWindow, Shot};
use tokio::sync::{Notify, oneshot};

use crate::{
    BridgeFailure,
    command_dispatch::blocking,
    design_draft_pictures::{Draft, DraftViews, Drafts},
    design_look::Drawing,
    html_preview::{PreviewHost, PreviewSession},
    open_workspace,
};

/// How long the window stays open with nothing to draw.
const IDLE: Duration = Duration::from_secs(10);
/// A second window helps once this many pictures wait and each is slow to draw.
/// It costs a web process of its own, so it is not there otherwise.
const SECOND_WINDOW_QUEUE: usize = 8;
/// This many pictures in a row that were not drawn, and no more are drawn ahead.
const NOTHING_DRAWN: u8 = 2;
const SLOW_PICTURE: Duration = Duration::from_millis(200);
const OPEN_VERSIONS: usize = 4;
const WIDTHS: std::ops::RangeInclusive<u32> = 64..=2560;
const LARGEST_VIEWPORT: u32 = 4096;

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub(crate) enum DesignPicture {
    // The url is a `data:` address of the PNG.
    // `warning` says why the picture was not written to disk.
    Ready {
        url: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        #[cfg_attr(test, ts(optional))]
        warning: Option<String>,
    },
    // There is none yet: ask again later.
    Later,
    // This screen has none to give: the Design has no page for it, or it was released
    // or removed.
    Unavailable,
    // This computer cannot draw pictures.
    Unsupported,
    // Its page never answered twice, so ticketd does not run it by itself.
    Stuck,
    // Its page reloaded or went to a website twice, so ticketd does not run it again.
    Leaves,
    // The version holds its page, but the File cannot be read on this computer.
    Absent,
}

const PNG_URL: &str = "data:image/png;base64,";

pub(crate) fn ready(png: &[u8], warning: Option<&str>) -> DesignPicture {
    let data = base64::engine::general_purpose::STANDARD.encode(png);
    DesignPicture::Ready {
        url: format!("{PNG_URL}{data}"),
        warning: warning.map(str::to_owned),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Job {
    artifact: String,
    /// A cover near the library or Chat viewport, not a named canvas screen.
    cover: bool,
    pub(crate) version: String,
    pub(crate) key: DesignPictureKey,
    pub(crate) destination: DesignDestination,
    /// Unfinished work, whose `version` names the screen's own Files.
    pub(crate) draft: Option<Draft>,
}

type Answer = oneshot::Sender<DesignPicture>;

/// One screen an Agent looks at.
struct AgentShot {
    drawing: Drawing,
    answer: oneshot::Sender<Result<Looked, Missed>>,
}

/// How many Designs wait to be drawn ahead.
const AHEAD: usize = ticketd_core::DESIGN_ARRIVALS;

/// What a window draws next.
enum Work {
    Screen(Job),
    /// A screen of a version that just arrived, which nobody has asked for yet.
    Ahead(Job),
    Agent(AgentShot),
}

/// What waits to be drawn. The picture asked for last is drawn first, since it is
/// the one somebody is looking at now.
#[derive(Default)]
pub(crate) struct Queue {
    waiting: Vec<Job>,
    cover_drawing: bool,
    /// Who waits for each picture, the one being drawn included.
    asked: Vec<((String, DesignPictureKey), Vec<Answer>)>,
    windows: usize,
    closed: bool,
    /// What Agents look at, in the order asked. Only one window draws it at a time,
    /// so it never keeps a person's canvas waiting.
    agent: VecDeque<AgentShot>,
    agent_drawing: bool,
    /// The screens of versions that just arrived, by Design, the one that changed
    /// last at the end. Drawn by one window, when nobody waits for anything.
    ahead: Vec<(String, VecDeque<Job>)>,
    ahead_drawing: bool,
    ahead_missed: u8,
}

impl Queue {
    pub(crate) fn ask(&mut self, job: Job, answer: Answer) {
        let id = (job.version.clone(), job.key.clone());
        let same = |other: &Job| other.version == job.version && other.key == job.key;
        for (_, screens) in &mut self.ahead {
            screens.retain(|ahead| !same(ahead));
        }
        if let Some((_, answers)) = self.asked.iter_mut().find(|(asked, _)| *asked == id) {
            answers.push(answer);
            // Not yet being drawn: it moves to the front.
            if let Some(at) = self.waiting.iter().position(same) {
                let mut waiting = self.waiting.remove(at);
                waiting.cover &= job.cover;
                self.waiting.push(waiting);
            }
            return;
        }
        self.asked.push((id, vec![answer]));
        self.waiting.push(job);
    }

    fn take(&mut self) -> Option<Work> {
        // Do not put both windows behind slow covers when a canvas opens.
        if let Some(at) = self.waiting.iter().rposition(|job| !job.cover) {
            return Some(Work::Screen(self.waiting.remove(at)));
        }
        if self.cover_drawing {
            return None;
        }
        if let Some(job) = self.waiting.pop() {
            self.cover_drawing = true;
            return Some(Work::Screen(job));
        }
        if self.agent_drawing {
            return None;
        }
        // One nobody waits for any more is not drawn.
        while let Some(asked) = self.agent.pop_front() {
            if !asked.answer.is_closed() {
                self.agent_drawing = true;
                return Some(Work::Agent(asked));
            }
        }
        if self.ahead_drawing {
            return None;
        }
        while let Some((_, screens)) = self.ahead.last_mut() {
            let Some(job) = screens.pop_front() else {
                self.ahead.pop();
                continue;
            };
            // Somebody who asks for it now waits for this one.
            let id = (job.version.clone(), job.key.clone());
            if self.asked.iter().all(|(asked, _)| *asked != id) {
                self.asked.push((id, Vec::new()));
                self.ahead_drawing = true;
                return Some(Work::Ahead(job));
            }
        }
        None
    }

    /// The screens of a Design's new version, in reading order. They take the place
    /// of what still waits of an older one.
    fn ahead(&mut self, artifact: &str, screens: Vec<Job>) {
        self.ahead.retain(|(waiting, _)| waiting != artifact);
        self.ahead.push((artifact.to_owned(), screens.into()));
        if self.ahead.len() > AHEAD {
            self.ahead.remove(0);
        }
    }

    /// Where the window draws nothing, or nothing can be kept, the rest is left to be
    /// asked for.
    fn drawn_ahead(&mut self, picture: &DesignPicture) {
        self.ahead_drawing = false;
        self.ahead_missed = match picture {
            DesignPicture::Later => self.ahead_missed + 1,
            DesignPicture::Ready {
                warning: Some(_), ..
            } => NOTHING_DRAWN,
            _ => 0,
        };
        if self.ahead_missed >= NOTHING_DRAWN {
            self.ahead.clear();
            self.ahead_missed = 0;
        }
    }

    fn has_work(&self) -> bool {
        if self.cover_drawing {
            return self.waiting.iter().any(|job| !job.cover);
        }
        let ahead = !self.ahead_drawing && !self.ahead.is_empty();
        !self.waiting.is_empty() || (!self.agent_drawing && (!self.agent.is_empty() || ahead))
    }

    /// The number of the window to open beside window `number`, when one would help.
    /// It is the other of the two, since window `number` still has its label.
    fn second_window(&mut self, number: usize) -> Option<usize> {
        let background = self.agent_drawing || self.ahead_drawing || self.cover_drawing;
        let helps = self.windows == 1
            && self.waiting.iter().any(|job| !job.cover)
            && (self.waiting.len() > SECOND_WINDOW_QUEUE || background);
        self.windows += usize::from(helps);
        helps.then_some(1 - number)
    }

    fn answer(&mut self, job: &Job, picture: &DesignPicture) {
        if job.cover {
            self.cover_drawing = false;
        }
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
    pub(crate) previews: PreviewHost,
    pub(crate) drafts: Drafts,
    /// How often the page of a version's screen hung or left by itself, until ticketd
    /// restarts.
    gave_up: Mutex<HashMap<(String, String), GaveUp>>,
    /// Names the next window. A closed window's name is free only once it is gone.
    windows: AtomicUsize,
}

/// This many times and a page is not drawn again.
const GIVE_UP: u8 = 2;

#[derive(Default, Clone, Copy)]
struct GaveUp {
    silent: u8,
    left: u8,
}

impl GaveUp {
    /// What its screen gets from now on, if the page is not drawn again.
    fn answer(self) -> Option<DesignPicture> {
        if self.left >= GIVE_UP {
            Some(DesignPicture::Leaves)
        } else {
            (self.silent >= GIVE_UP).then_some(DesignPicture::Stuck)
        }
    }
}

impl Default for Pictures {
    fn default() -> Self {
        Self {
            queue: Mutex::default(),
            more: Notify::new(),
            previews: PreviewHost::for_pictures(),
            drafts: Drafts::default(),
            gave_up: Mutex::default(),
            windows: AtomicUsize::new(0),
        }
    }
}

impl Pictures {
    fn queue(&self) -> MutexGuard<'_, Queue> {
        self.queue.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Another Design's cover can be in flight for the full draw timeout when
    /// a canvas opens. Recheck demand as it arrives, before that cover finishes.
    async fn help_for_slow_picture(&self, number: usize) -> Option<usize> {
        tokio::time::sleep(SLOW_PICTURE).await;
        loop {
            {
                let mut queue = self.queue();
                if queue.closed || queue.windows != 1 {
                    return None;
                }
                if let Some(other) = queue.second_window(number) {
                    return Some(other);
                }
            }
            self.more.notified().await;
        }
    }

    fn gave_up(&self) -> MutexGuard<'_, HashMap<(String, String), GaveUp>> {
        self.gave_up.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// What the screen gets instead, if its page is one that is not drawn again.
    pub(crate) fn given_up(&self, job: &Job) -> Option<DesignPicture> {
        let page = (job.version.clone(), job.key.screen.clone());
        self.gave_up().get(&page).copied().and_then(GaveUp::answer)
    }

    /// What a screen gets when no picture was taken of it.
    fn missed(&self, job: &Job, missed: &Missed) -> DesignPicture {
        tracing::debug!(%missed, "no picture yet");
        let page = (job.version.clone(), job.key.screen.clone());
        match missed {
            Missed::NotDrawn("no answer") => self.gave_up().entry(page).or_default().silent += 1,
            Missed::NotDrawn("left") => self.gave_up().entry(page).or_default().left += 1,
            _ => {}
        }
        self.given_up(job).unwrap_or(DesignPicture::Later)
    }

    /// Opens the window that draws, with a name no window has had.
    fn open_window(&self, app: &AppHandle) -> Option<PictureWindow<tauri::Wry>> {
        let number = self.windows.fetch_add(1, Ordering::Relaxed);
        PictureWindow::open(app, &format!("design-pictures-{number}"))
            .inspect_err(|error| tracing::warn!(%error, "could not open the picture window"))
            .ok()
    }

    /// Stops drawing and closes the windows, so they never keep ticketd running.
    pub(crate) fn close(&self) {
        let mut queue = self.queue();
        queue.closed = true;
        queue.waiting.clear();
        queue.asked.clear();
        queue.agent.clear();
        queue.ahead.clear();
        drop(queue);
        self.more.notify_waiters();
        self.previews.shutdown();
        self.drafts.clear();
    }
}

/// How large the first page of a Design without a list is drawn.
const PAGE_VIEWPORT: (u32, u32) = (1280, 800);

/// The screen a version's list names, or its first: what to draw and how large.
/// Without a usable list, the version's first `page`.
pub(crate) fn job(
    status: ArtifactDesignStatus,
    page: Option<String>,
    artifact: String,
    version: String,
    screen: Option<&str>,
    width: u32,
    dark: bool,
) -> Option<Job> {
    let ArtifactDesignStatus::Ready { design } = status else {
        // No screen can be named, only the Design's picture.
        let file = page.filter(|_| screen.is_none())?;
        return Some(Job {
            artifact,
            cover: true,
            version,
            key: DesignPictureKey {
                // No screen of a list has an empty ID.
                screen: String::new(),
                viewport: PAGE_VIEWPORT,
                width: width.clamp(*WIDTHS.start(), *WIDTHS.end()),
                dark,
            },
            destination: DesignDestination {
                file,
                query: String::new(),
                hash: String::new(),
            },
            draft: None,
        });
    };
    let cover = screen.is_none();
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
        cover,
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
        draft: None,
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

pub(crate) fn address(session: &PreviewSession, at: &DesignDestination) -> Option<Url> {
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
#[allow(clippy::too_many_arguments)] // Named IPC fields and the injected handles.
pub(crate) async fn design_picture(
    app: AppHandle,
    artifact_id: String,
    version_id: String,
    screen: Option<String>,
    width: u32,
    dark: bool,
    stored: Option<bool>,
) -> Result<DesignPicture, BridgeFailure> {
    if !cfg!(any(target_os = "macos", windows)) {
        return Ok(DesignPicture::Unsupported);
    }
    let of = (artifact_id.clone(), version_id.clone());
    let found = blocking(move || {
        let workspace = open_workspace()?;
        let status = workspace.artifact_design(&artifact_id, Some(&version_id))?;
        let page = match status {
            ArtifactDesignStatus::Ready { .. } => None,
            _ => workspace.design_first_page(&artifact_id, &version_id)?,
        };
        let Some(job) = job(
            status,
            page,
            artifact_id,
            version_id,
            screen.as_deref(),
            width,
            dark,
        ) else {
            return Ok((None, None));
        };
        let kept = workspace.design_picture(&job.artifact, &job.version, &job.key)?;
        let kept = match kept {
            Some(png) => Some((png, workspace.design_pictures_not_kept()?)),
            None => None,
        };
        Ok::<_, ticketd_core::Error>((Some(job), kept))
    })
    .await
    .map_err(|_| BridgeFailure::plain("Could not read the Design."))?;
    let found = match found {
        Ok(found) => found,
        // A busy database passes; only a version that can never be drawn says so.
        Err(_) => return Ok(unread(open_workspace, of.0, of.1).await),
    };
    let job = match found {
        (_, Some((png, warning))) => return Ok(ready(&png, warning)),
        (Some(job), None) => job,
        (None, None) => return Ok(DesignPicture::Unavailable),
    };
    if let Some(instead) = app.state::<Pictures>().given_up(&job) {
        return Ok(instead);
    }
    // Walking past a version draws nothing: it is asked for again where you stop.
    if stored == Some(true) {
        return Ok(DesignPicture::Later);
    }
    let (answer, drawn) = oneshot::channel();
    if !add_work(&app, |queue| queue.ask(job, answer)) {
        return Ok(DesignPicture::Later);
    }
    Ok(drawn.await.unwrap_or(DesignPicture::Later))
}

/// What a screen gets when its version could not be read.
async fn unread<W: std::ops::Deref<Target = Workspace> + 'static>(
    open: impl Fn() -> Result<W, Error> + Send + 'static,
    artifact: String,
    version: String,
) -> DesignPicture {
    let never = blocking(move || open()?.design_never_pictured(&artifact, &version)).await;
    if matches!(never, Ok(Ok(true))) {
        DesignPicture::Unavailable
    } else {
        DesignPicture::Later
    }
}

/// A preview of the job's version, or what its screen gets instead.
async fn open_pages<W: std::ops::Deref<Target = Workspace> + 'static>(
    previews: &PreviewHost,
    open: impl Fn() -> Result<W, Error> + Clone + Send + Sync + 'static,
    job: &Job,
) -> Result<(PreviewSession, Arc<ArtifactHtmlSession>), DesignPicture> {
    let opened = previews
        .open_for_pictures(open.clone(), job.artifact.clone(), job.version.clone())
        .await;
    match opened {
        Ok(opened) => Ok(opened),
        Err(_) => Err(unread(open, job.artifact.clone(), job.version.clone()).await),
    }
}

/// Puts work into the queue and sees that a window draws it. `false` as ticketd quits.
pub(crate) fn add_work(app: &AppHandle, add: impl FnOnce(&mut Queue)) -> bool {
    let pictures = app.state::<Pictures>();
    let start = {
        let mut queue = pictures.queue();
        if queue.closed {
            return false;
        }
        add(&mut queue);
        let start = queue.windows == 0;
        queue.windows += usize::from(start);
        start
    };
    if start {
        tauri::async_runtime::spawn(draw(app.clone(), 0));
    }
    pictures.more.notify_one();
    true
}

/// Queues the screens of a version that just arrived.
pub(crate) fn draw_ahead(app: &AppHandle, artifact: &str, screens: Vec<Job>) {
    add_work(app, |queue| queue.ahead(artifact, screens));
}

/// Draws one screen an Agent looks at, behind everything a person waits for. None
/// where no window can draw.
pub(crate) fn camera(app: &AppHandle) -> Option<crate::design_look::Camera> {
    if !cfg!(any(target_os = "macos", windows)) {
        return None;
    }
    let app = app.clone();
    Some(Arc::new(move |drawing| {
        let (answer, drawn) = oneshot::channel();
        let asked = add_work(&app, |queue| {
            queue.agent.push_back(AgentShot { drawing, answer });
        });
        Box::pin(async move {
            let closing = || Missed::Failed("ticketd is closing.".to_owned());
            if !asked {
                return Err(closing());
            }
            drawn.await.unwrap_or_else(|_| Err(closing()))
        })
    }))
}

/// The window of one drawing loop, and the Design whose pages it ran. A page leaves
/// nothing to a drawing of another Design, and after a missed picture there is no window.
struct Kept<W> {
    window: Option<(String, W)>,
}

impl<W> Kept<W> {
    fn for_design(&mut self, design: &str, open: impl FnOnce() -> Option<W>) -> Option<&W> {
        if self.window.as_ref().is_some_and(|(of, _)| of != design) {
            self.window = None;
        }
        if self.window.is_none() {
            self.window = open().map(|window| (design.to_owned(), window));
        }
        self.window.as_ref().map(|(_, window)| window)
    }

    /// Lets the window go after a picture that was missed. `true` when the job is worth
    /// one more try: the page before it would not leave, so its own was never asked for.
    fn try_again<T>(&mut self, drawn: &Result<T, Missed>, tried: &mut bool) -> bool {
        let Err(missed) = drawn else { return false };
        self.window = None;
        *missed == Missed::Occupied && !std::mem::replace(tried, true)
    }
}

/// A look whose page the preview did not give shows something else.
fn only_served(
    drawn: Result<Looked, Missed>,
    served: impl FnOnce() -> bool,
) -> Result<Looked, Missed> {
    match drawn {
        Ok(_) if !served() => Err(Missed::Refused),
        drawn => drawn,
    }
}

/// One window's work, until nothing has waited for a while.
async fn draw(app: AppHandle, number: usize) {
    let pictures = app.state::<Pictures>();
    let mut window = Kept { window: None };
    let mut versions: Vec<(String, PreviewSession, Arc<ArtifactHtmlSession>)> = Vec::new();
    let mut unsaved = DraftViews::default();
    loop {
        let work = {
            let mut queue = pictures.queue();
            if queue.closed {
                break;
            }
            queue.take()
        };
        let Some(work) = work else {
            if tokio::time::timeout(IDLE, pictures.more.notified())
                .await
                .is_ok()
            {
                continue;
            }
            let mut queue = pictures.queue();
            if queue.has_work() {
                continue;
            }
            queue.windows -= 1;
            drop(queue);
            unsaved.close(&pictures.previews);
            close(&pictures.previews, versions);
            return;
        };
        let drawing = async {
            match work {
                Work::Screen(job) => {
                    let picture =
                        screen(&app, &mut window, &mut versions, &mut unsaved, &job).await;
                    pictures.queue().answer(&job, &picture);
                }
                Work::Ahead(job) => {
                    let picture = match pictures.given_up(&job) {
                        Some(instead) => instead,
                        None => screen(&app, &mut window, &mut versions, &mut unsaved, &job).await,
                    };
                    let mut queue = pictures.queue();
                    queue.answer(&job, &picture);
                    queue.drawn_ahead(&picture);
                }
                Work::Agent(AgentShot { drawing, answer }) => {
                    let open = || pictures.open_window(&app);
                    let mut tried = false;
                    let looked = loop {
                        let looked = match window.for_design(&drawing.design, open) {
                            Some(window) => {
                                only_served(window.look(&drawing.shot).await, &drawing.served)
                            }
                            None => Err(Missed::Failed(
                                "The window that draws could not be opened.".to_owned(),
                            )),
                        };
                        if !window.try_again(&looked, &mut tried) {
                            break looked;
                        }
                    };
                    let _ = answer.send(looked);
                    pictures.queue().agent_drawing = false;
                    pictures.more.notify_one();
                }
            }
        };
        // A background picture or an Agent's look can also be the slow one.
        // Give a visible screen its own window without cancelling that work.
        tokio::pin!(drawing);
        tokio::select! {
            () = &mut drawing => {}
            helper = pictures.help_for_slow_picture(number) => {
                if let Some(other) = helper {
                    tauri::async_runtime::spawn(draw_second(app.clone(), other));
                }
                drawing.await;
            }
        }
    }
    unsaved.close(&pictures.previews);
    close(&pictures.previews, versions);
}

/// Draws one screen, asked for or ahead, of a version or of unfinished work. A
/// window that missed it is let go, and what was missed is counted against the screen.
async fn screen(
    app: &AppHandle,
    window: &mut Kept<PictureWindow<tauri::Wry>>,
    versions: &mut Vec<(String, PreviewSession, Arc<ArtifactHtmlSession>)>,
    unsaved: &mut DraftViews,
    job: &Job,
) -> DesignPicture {
    let pictures = app.state::<Pictures>();
    let open = || pictures.open_window(app);
    let mut tried = false;
    let taken = loop {
        let taken = match (window.for_design(&job.artifact, open), &job.draft) {
            (Some(window), Some(draft)) => unsaved.take(&pictures, window, job, draft).await,
            (Some(window), None) => take(&pictures.previews, window, versions, job).await,
            (None, _) => Ok(DesignPicture::Later),
        };
        if !window.try_again(&taken, &mut tried) {
            break taken;
        }
    };
    match taken {
        Ok(picture) => {
            if matches!(picture, DesignPicture::Ready { .. }) {
                let page = (job.version.clone(), job.key.screen.clone());
                pictures.gave_up().remove(&page);
            }
            picture
        }
        Err(missed) => pictures.missed(job, &missed),
    }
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
) -> Result<DesignPicture, Missed> {
    let at = match versions.iter().position(|(id, ..)| *id == job.version) {
        Some(at) => at,
        None => {
            let (preview, session) = match open_pages(previews, open_workspace, job).await {
                Ok(opened) => opened,
                Err(instead) => return Ok(instead),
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
        // A page the version does not hold was removed; one it holds may come back.
        let held = session.holds(&job.destination.file);
        previews.close(&versions.remove(at).1.token);
        return Ok(if held {
            DesignPicture::Absent
        } else {
            DesignPicture::Unavailable
        });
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
    // An error answer draws as a page of its own, and is not the screen.
    if !previews.document_served(&preview.token) {
        previews.close(&versions.remove(at).1.token);
        return Err(Missed::Refused);
    }
    // Neither is a page without a File that has not arrived: the next time looks again.
    let lacked = previews.take_missing(&preview.token);
    if lacked.iter().any(|path| session.awaits(path)) {
        previews.close(&versions.remove(at).1.token);
        return Ok(DesignPicture::Later);
    }
    let session = Arc::clone(session);
    let key = job.key.clone();
    let kept = blocking(move || {
        let workspace = open_workspace()?;
        match session.keep_picture(&workspace, &key, &png) {
            Ok(kept) => Ok::<_, ticketd_core::Error>(kept.then(|| ready(&png, None))),
            // A picture the disk did not take is shown all the same.
            Err(error) => match workspace.design_pictures_not_kept()? {
                Some(warning) => Ok(Some(ready(&png, Some(warning)))),
                None => Err(error),
            },
        }
    })
    .await;
    match kept {
        Ok(Ok(Some(picture))) => Ok(picture),
        _ => {
            previews.close(&versions.remove(at).1.token);
            Ok(DesignPicture::Later)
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
    let picture = design_picture(app, artifact_id, version_id, screen, width, dark, None).await?;
    let DesignPicture::Ready { url, .. } = picture else {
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
    #![allow(clippy::unwrap_used, clippy::panic)]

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
            cover: false,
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
            draft: None,
        }
    }

    #[test]
    fn a_design_without_a_list_is_pictured_by_its_first_page() {
        let drawn = |screen: Option<&str>| {
            job(
                ArtifactDesignStatus::None,
                Some("index.html".into()),
                "artifact".into(),
                "version".into(),
                screen,
                640,
                false,
            )
        };
        let picture = drawn(None).unwrap();
        assert_eq!(picture.destination.file, "index.html");
        assert_eq!(picture.key.viewport, (1280, 800));
        assert!(drawn(Some("pay")).is_none());
    }

    /// What a window takes next, by the screen's ID.
    fn next(queue: &mut Queue) -> Option<String> {
        queue.take().map(|work| match work {
            Work::Screen(job) => job.key.screen,
            Work::Ahead(job) => {
                queue.drawn_ahead(&ready(b"png", None));
                job.key.screen
            }
            Work::Agent(_) => {
                queue.agent_drawing = false;
                "an Agent's".into()
            }
        })
    }

    fn ahead_of(artifact: &str, screens: &[&str]) -> Vec<Job> {
        screens
            .iter()
            .map(|screen| Job {
                artifact: artifact.into(),
                ..wanted(screen)
            })
            .collect()
    }

    #[test]
    fn what_is_drawn_ahead_comes_after_everything_somebody_waits_for() {
        let mut queue = Queue::default();
        queue.ahead("shop", ahead_of("shop", &["bag", "pay"]));
        let (answer, _wait) = oneshot::channel();
        let drawing = Drawing {
            design: "artifact".into(),
            shot: Shot {
                url: Url::parse("http://127.0.0.1/").unwrap(),
                viewport: (340, 648),
                width: 340,
                dark: false,
                read: None,
            },
            served: Box::new(|| true),
        };
        queue.agent.push_back(AgentShot { drawing, answer });
        queue.ask(wanted("now"), oneshot::channel().0);

        let order: Vec<_> = std::iter::from_fn(|| next(&mut queue)).collect();

        // A person, then the Agent, then the arrived version in reading order.
        assert_eq!(order, ["now", "an Agent's", "bag", "pay"]);
    }

    #[test]
    fn a_newer_version_takes_the_place_of_the_older_and_three_designs_wait_at_most() {
        let mut queue = Queue::default();
        queue.ahead("one", ahead_of("one", &["one-old"]));
        queue.ahead("two", ahead_of("two", &["two"]));
        queue.ahead("one", ahead_of("one", &["one-new"]));
        queue.ahead("three", ahead_of("three", &["three"]));
        queue.ahead("four", ahead_of("four", &["four"]));

        let order: Vec<_> = std::iter::from_fn(|| next(&mut queue)).collect();

        // The Design that changed last first; the one that waited longest is left out.
        assert_eq!(order, ["four", "three", "one-new"]);
    }

    #[test]
    fn a_screen_somebody_asks_for_is_not_drawn_a_second_time_ahead() {
        let mut queue = Queue::default();
        queue.ahead("artifact", ahead_of("artifact", &["bag", "pay"]));
        queue.ask(wanted("pay"), oneshot::channel().0);

        let order: Vec<_> = std::iter::from_fn(|| next(&mut queue)).collect();

        // "pay" stays asked for, as it has no answer yet.
        assert_eq!(order, ["pay", "bag"]);
    }

    #[test]
    fn a_window_that_draws_nothing_gives_up_what_it_drew_ahead() {
        let mut queue = Queue::default();
        queue.ahead("shop", ahead_of("shop", &["bag", "pay", "done"]));
        for _ in 0..2 {
            assert!(matches!(queue.take(), Some(Work::Ahead(_))));
            queue.drawn_ahead(&DesignPicture::Later);
        }
        assert!(queue.take().is_none());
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

    #[tokio::test(start_paused = true)]
    async fn a_canvas_opened_while_a_cover_is_stuck_gets_another_window() {
        let pictures = Pictures::default();
        pictures.queue().windows = 1;
        let help = pictures.help_for_slow_picture(0);
        tokio::pin!(help);
        // A slow cover on its own does not justify a second window.
        assert!(
            tokio::time::timeout(SLOW_PICTURE * 2, &mut help)
                .await
                .is_err()
        );
        for screen in 0..=SECOND_WINDOW_QUEUE {
            pictures
                .queue()
                .ask(wanted(&screen.to_string()), oneshot::channel().0);
            pictures.more.notify_one();
        }
        // Nobody has answered the cover yet.
        assert_eq!(
            tokio::time::timeout(SLOW_PICTURE, &mut help).await.ok(),
            Some(Some(1))
        );
        assert_eq!(pictures.queue().windows, 2);
    }

    #[test]
    fn two_slow_library_covers_leave_a_window_for_a_newly_opened_canvas() {
        let mut queue = Queue {
            windows: 1,
            ..Queue::default()
        };
        let cover = |screen| Job {
            cover: true,
            ..wanted(screen)
        };
        queue.ask(cover("one"), oneshot::channel().0);
        queue.ask(cover("two"), oneshot::channel().0);
        let first = taken(&mut queue);
        assert_eq!(first.key.screen, "two");
        assert_eq!(queue.second_window(0), None);
        assert!(queue.take().is_none());
        assert!(!queue.has_work());
        queue.ask(wanted("payment"), oneshot::channel().0);
        assert_eq!(queue.second_window(0), Some(1));
        assert_eq!(taken(&mut queue).key.screen, "payment");
        queue.answer(&first, &DesignPicture::Later);
        assert_eq!(taken(&mut queue).key.screen, "one");
    }

    #[tokio::test(start_paused = true)]
    async fn one_visible_screen_does_not_wait_for_background_work() {
        for agent in [false, true] {
            let pictures = Pictures::default();
            {
                let mut queue = pictures.queue();
                queue.windows = 1;
                queue.agent_drawing = agent;
                queue.ahead_drawing = !agent;
                queue.ask(wanted("visible"), oneshot::channel().0);
            }
            let helper =
                tokio::time::timeout(SLOW_PICTURE * 2, pictures.help_for_slow_picture(0)).await;
            assert_eq!(helper.ok(), Some(Some(1)));
            let mut queue = pictures.queue();
            assert_eq!(next(&mut queue).as_deref(), Some("visible"));
            assert_eq!(queue.windows, 2);
        }
    }

    #[test]
    fn a_second_window_never_takes_the_number_of_the_one_still_open() {
        // The first window has closed and the one opened beside it is left.
        for open in [0, 1] {
            let mut queue = Queue {
                windows: 1,
                ..Queue::default()
            };
            for screen in 0..=SECOND_WINDOW_QUEUE {
                queue.ask(wanted(&screen.to_string()), oneshot::channel().0);
            }
            assert_eq!(queue.second_window(open), Some(1 - open));
            // There are never more than two.
            assert_eq!(queue.second_window(open), None);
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

        let next = taken(&mut queue);
        assert_eq!(next.key.screen, "bag");
        queue.answer(&next, &DesignPicture::Later);
        assert_eq!(bag_drawn.try_recv(), Ok(DesignPicture::Later));
        assert_eq!(bag_drawn_again.try_recv(), Ok(DesignPicture::Later));
        assert_eq!(taken(&mut queue).key.screen, "pay");
        assert!(queue.take().is_none());
    }

    #[test]
    fn a_page_that_never_answers_twice_is_not_drawn_again() {
        let pictures = Pictures::default();
        let job = wanted("bag");
        let silent = Missed::NotDrawn("no answer");
        assert_eq!(pictures.missed(&job, &silent), DesignPicture::Later);
        // A slow page or a locked screen is not a page that hangs.
        for _ in 0..3 {
            let slow = Missed::NotDrawn("hidden");
            assert_eq!(pictures.missed(&job, &slow), DesignPicture::Later);
        }
        assert_eq!(pictures.given_up(&job), None);

        assert_eq!(pictures.missed(&job, &silent), DesignPicture::Stuck);

        assert_eq!(pictures.given_up(&job), Some(DesignPicture::Stuck));
        assert_eq!(pictures.given_up(&wanted("pay")), None);
        let changed = Job {
            version: "next".into(),
            ..job
        };
        assert_eq!(pictures.given_up(&changed), None);
    }

    #[test]
    fn a_page_that_leaves_by_itself_twice_is_not_drawn_again() {
        let pictures = Pictures::default();
        let job = wanted("bag");
        let left = Missed::NotDrawn("left");

        assert_eq!(pictures.missed(&job, &left), DesignPicture::Later);
        assert_eq!(pictures.missed(&job, &left), DesignPicture::Leaves);

        assert_eq!(pictures.given_up(&job), Some(DesignPicture::Leaves));
        assert_eq!(pictures.given_up(&wanted("pay")), None);
    }

    #[tokio::test]
    async fn a_database_that_is_busy_asks_again_later() {
        let previews = PreviewHost::for_pictures();
        let open = || Err::<Box<Workspace>, _>(Error::Artifact("the database is busy".into()));

        let opened = open_pages(&previews, open, &wanted("bag")).await;

        assert_eq!(opened.err(), Some(DesignPicture::Later));
    }

    #[test]
    fn a_window_is_not_kept_for_another_design_or_after_a_missed_picture() {
        let mut opened = 0;
        let mut open = || {
            opened += 1;
            Some(opened)
        };
        let mut kept = Kept { window: None };
        assert_eq!(kept.for_design("shop", &mut open), Some(&1));
        assert_eq!(kept.for_design("shop", &mut open), Some(&1));
        assert_eq!(kept.for_design("bank", &mut open), Some(&2));

        let mut tried = false;
        assert!(!kept.try_again(&Ok(()), &mut tried));
        assert_eq!(kept.for_design("bank", &mut open), Some(&2));
        assert!(!kept.try_again::<()>(&Err(Missed::Refused), &mut tried));
        assert_eq!(kept.for_design("bank", &mut open), Some(&3));
        // A page that would not leave is the page before: one more try, in a new window.
        assert!(kept.try_again::<()>(&Err(Missed::Occupied), &mut tried));
        assert_eq!(kept.for_design("bank", &mut open), Some(&4));
        assert!(!kept.try_again::<()>(&Err(Missed::Occupied), &mut tried));
    }

    #[test]
    fn a_look_at_a_page_the_preview_did_not_give_is_not_a_picture() {
        let drawn = || {
            Ok(Looked {
                png: b"blank".to_vec(),
                report: String::new(),
                one_color: true,
            })
        };
        assert!(only_served(drawn(), || true).is_ok());
        assert_eq!(only_served(drawn(), || false).err(), Some(Missed::Refused));
    }

    fn taken(queue: &mut Queue) -> Job {
        match queue.take() {
            Some(Work::Screen(job)) => job,
            _ => panic!("expected a person's picture"),
        }
    }

    #[test]
    fn what_an_agent_looks_at_waits_for_the_person_and_takes_one_window() {
        let drawing = || Drawing {
            design: "artifact".into(),
            shot: Shot {
                url: Url::parse("http://127.0.0.1:1/p").unwrap(),
                viewport: (390, 844),
                width: 390,
                dark: false,
                read: None,
            },
            served: Box::new(|| true),
        };
        let mut queue = Queue::default();
        let (answer, _first) = oneshot::channel();
        queue.agent.push_back(AgentShot {
            drawing: drawing(),
            answer,
        });
        // One nobody waits for any more.
        queue.agent.push_back(AgentShot {
            drawing: drawing(),
            answer: oneshot::channel().0,
        });
        let (answer, _third) = oneshot::channel();
        queue.agent.push_back(AgentShot {
            drawing: drawing(),
            answer,
        });
        queue.ask(wanted("bag"), oneshot::channel().0);

        assert_eq!(taken(&mut queue).key.screen, "bag");
        assert!(matches!(queue.take(), Some(Work::Agent(_))));
        // The other window stays free for the person.
        assert!(queue.take().is_none());
        assert!(!queue.has_work());
        queue.agent_drawing = false;
        assert!(matches!(queue.take(), Some(Work::Agent(_))));
        assert!(queue.agent.is_empty());
    }
}
