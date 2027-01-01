//! Joins the browsers of agents to the Chats that ask for them and to the window that shows them.
//! These are not the person's Browser tabs, see `browser`.

#[cfg(test)]
mod program_tests;
mod sites;

use std::{
    collections::HashMap,
    io,
    path::Path,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use base64::{Engine, engine::general_purpose::STANDARD};
use tauri::{AppHandle, Emitter, Manager, State, Window, ipc::Channel};
use ticketd_browser_use::{
    Allowed, Asker, BROWSER_VERSION, BrowserJobs, BrowserView, Control, Ended, Holder, Input,
    InstallState, May, Picture, Pictures, Refused, Setup, Source, Verdict, Which, Who,
    download_size,
};
use ticketd_chat_host::{CallerAdmission, HostError, PersonTurn, SiteAnswer};
use ticketd_connectors::reads::ReadError;
use ticketd_core::{
    Workspace,
    app_channel::{AppCaller, AppReply},
    browser_use::{
        BrowserAction, KeepOn, KeepQuestion, PART, SiteQuestion, Unreadable, offered_in,
    },
};
use tokio::{sync::watch, time::Interval};
use uuid::Uuid;

use self::sites::Sites;
use crate::{BridgeFailure, app_channel::AppPart, chat_commands::ChatBridge, chats::Chats};

const CHANGED: &str = "agent-browsers-changed";
const SETTINGS_CHANGED: &str = "agent-browser-settings-changed";

/// Whether a Chat's context tells its agent about the browser: it is on, and its programs are ready.
static OFFERED: AtomicBool = AtomicBool::new(false);

pub(crate) fn is_offered() -> bool {
    OFFERED.load(Ordering::Relaxed)
}

/// A viewer that draws nothing for this long is gone: the window was reloaded, or it hangs.
const DRAWN: Duration = Duration::from_secs(5);

/// How often a watched browser looks whether its window is still in view.
const LOOK: Duration = Duration::from_millis(500);

/// Quitting waits this long for the browsers. What is left ends with ticketd, and its files at the next
/// start.
const QUIT: Duration = Duration::from_secs(5);

/// What an agent reads when a person gives a page back after its Turn is over. The person sees it in the Chat
/// as their own message, because their click sent it.
const HANDED_BACK: &str = "The browser page is yours again. Look at it before you go on.";

pub(crate) struct AgentBrowsers {
    jobs: BrowserJobs,
    sites: Sites,
    viewers: Mutex<HashMap<Uuid, watch::Sender<u64>>>,
    /// The messages of hand backs in the Chats, each with the one that its browser waits for. Locked while one
    /// is sent, because its Turn may ask for the page before we know the message's ID.
    handed_back: tokio::sync::Mutex<HashMap<String, Uuid>>,
    /// Where the pinned programs come from. `None` when there is no browser for agents here.
    programs: Option<Source>,
    /// One turn of the switch at a time, so that a download follows the last one.
    turning: Mutex<u64>,
}

/// An agent in the Turn that a person started.
#[derive(Clone)]
struct InTurn {
    caller: CallerAdmission,
    turn: PersonTurn,
    /// The hand back that started it.
    handed_back: Option<Uuid>,
    browsers: Arc<AgentBrowsers>,
    chats: Arc<Chats>,
}

impl Asker for InTurn {
    fn who(&self) -> Who {
        let identity = self.caller.identity();
        Who {
            chat: identity.chat_id.clone(),
            agent: identity.participant_id.clone(),
            turn: self.turn.number,
            message: self.handed_back,
        }
    }

    fn while_allowed<T>(&self, effect: impl FnOnce() -> T) -> Result<T, Refused> {
        self.caller
            .with_person_turn(effect)
            .map_err(|error| Refused::new(error.code(), error.to_string()))
    }

    async fn ended(&self) {
        self.caller.ended().await;
    }

    async fn may_keep(
        &self,
        request: Uuid,
        site: &str,
        pictures: usize,
        on: &KeepOn,
    ) -> Result<bool, Refused> {
        let host = self
            .chats
            .started_host()
            .ok_or_else(|| no_question(&ReadError::APPROVAL_UNAVAILABLE))?;
        // A record that isn't there is told before anybody is asked.
        let on = on.clone();
        let record =
            in_workspace(move |workspace| record_name(workspace, &on).map_err(not_saved)).await?;
        let question = KeepQuestion {
            asker: self.name().await,
            origin: site.to_owned(),
            pictures,
            record,
        };
        host.ask_keep(self.caller.clone(), request, question)
            .await
            .map_err(|error| not_asked(error, "Nothing was saved."))
    }

    async fn keep(
        &self,
        request_id: String,
        name: String,
        png: Vec<u8>,
        on: &KeepOn,
    ) -> Result<String, Refused> {
        let on = on.clone();
        in_workspace(move |workspace| save_picture(workspace, &request_id, &name, &png, &on)).await
    }

    async fn may_use(&self, request: Uuid, site: &str, purpose: &str) -> Result<Verdict, Refused> {
        let host = self
            .chats
            .started_host()
            .ok_or_else(|| no_question(&ReadError::APPROVAL_UNAVAILABLE))?;
        let question = SiteQuestion::new(self.name().await, site.to_owned(), purpose);
        let answer = host
            .ask_site(self.caller.clone(), request, question)
            .await
            .map_err(|error| not_asked(error, "Nothing was opened."))?;
        Ok(match answer {
            SiteAnswer::ThisTask { pictures } => Verdict::ThisTask { pictures },
            SiteAnswer::No => Verdict::No,
            SiteAnswer::Always { pictures } => {
                // A yes that comes after the Turn saves nothing.
                self.while_allowed(|| ())?;
                self.browsers.sites.allow(site, pictures).map_err(|error| {
                    tracing::warn!(%error, "could not save an allowed site");
                    Refused::new(
                        "not_saved",
                        "The person allowed the site, but ticketd could not save that, so nothing was opened. Tell them.",
                    )
                })?;
                Verdict::Always
            }
        })
    }
}

impl InTurn {
    /// Who the question names.
    async fn name(&self) -> String {
        let caller = self.caller.caller();
        let name =
            tokio::task::spawn_blocking(move || asker_name(&*crate::open_workspace()?, &caller))
                .await;
        match name {
            Ok(Ok(name)) => name,
            _ => "An agent in this Chat".to_owned(),
        }
    }
}

/// The Chat's agent, also when one of its sub-agents asks: they share its browser, so the yes covers all of
/// them.
fn asker_name(workspace: &Workspace, caller: &AppCaller) -> Result<String, ticketd_core::Error> {
    Ok(match &caller.agent_id {
        Some(agent) => workspace.agent(agent)?.name,
        // The Chat's own agent has no name of its own: it is its agent app.
        None => {
            crate::chat_view::harness_name(&workspace.chat(&caller.chat_id)?.harness).to_owned()
        }
    })
}

/// The words that a connector's question uses for the same troubles.
fn no_question(error: &ReadError) -> Refused {
    Refused::new(error.code, format!("{} {}", error.why, error.next))
}

/// Runs `work` on the Workspace, away from the runtime. Its error says what became of the picture.
async fn in_workspace<T: Send + 'static>(
    work: impl FnOnce(&mut Workspace) -> Result<T, String> + Send + 'static,
) -> Result<T, Refused> {
    let done = tokio::task::spawn_blocking(move || {
        work(&mut *crate::open_workspace().map_err(not_saved)?)
    });
    done.await
        .unwrap_or_else(|error| {
            tracing::error!(%error, "keeping a picture of an agent's browser failed");
            Err(
                "ticketd failed in the middle. Look at the record's Files before you ask again."
                    .to_owned(),
            )
        })
        .map_err(|why| Refused::new("not_saved", why))
}

fn not_saved(why: ticketd_core::Error) -> String {
    format!("The picture was not saved: {why}")
}

/// The record as the person reads it in the question. One that takes no File is refused here, before
/// anybody is asked.
fn record_name(workspace: &mut Workspace, on: &KeepOn) -> Result<String, ticketd_core::Error> {
    Ok(match on {
        KeepOn::Ticket(reference) => {
            let ticket = workspace.show_ticket(reference)?;
            if ticket.trashed {
                return Err(ticketd_core::Error::Trashed(ticket.reference));
            }
            format!("{} {}", ticket.reference, ticket.title)
        }
        KeepOn::Plan(id) => {
            let plan = workspace.show_plan_overview(id)?.plan;
            format!("the Plan “{}”", plan.name)
        }
    })
}

/// One picture as a File on its record, by the same way as `ticketd attachment add`. The bytes are
/// ticketd's own, so the agent never hands over a path.
fn save_picture(
    workspace: &mut Workspace,
    request_id: &str,
    name: &str,
    png: &[u8],
    on: &KeepOn,
) -> Result<String, String> {
    let destination = workspace
        .begin_attachment_upload(request_id, None)
        .map_err(not_saved)?;
    let in_drive = matches!(
        destination,
        ticketd_core::AttachmentUploadDestination::GoogleDrive { .. }
    );
    // The File takes its name from the path. The path is part of the request, so it comes from the
    // request ID: the same one again is then the same request.
    let folder = std::env::temp_dir().join(format!("ticketd-{}", request_id.replace(':', "-")));
    let path = folder.join(name);
    let stored = std::fs::create_dir_all(&folder)
        .and_then(|()| std::fs::write(&path, png))
        .map_err(ticketd_core::Error::from)
        .and_then(|()| {
            let path = path.to_string_lossy().into_owned();
            workspace.store_attachment(request_id, destination, path, None)
        });
    let _ = std::fs::remove_dir_all(&folder);
    let file = stored.map_err(|error| {
        if in_drive {
            // A lost answer doesn't say whether the picture arrived.
            format!("The upload to Drive did not finish: {error}. Tell the person, and don't ask again before they looked there.")
        } else {
            not_saved(error)
        }
    })?;
    let (linked, record) = match on {
        KeepOn::Ticket(reference) => (
            workspace
                .set_ticket_attachment(reference, &file.id, true)
                .map(drop),
            reference.clone(),
        ),
        KeepOn::Plan(id) => (
            workspace.set_plan_attachment(id, &file.id, true).map(drop),
            format!("--plan {id}"),
        ),
    };
    linked.map_err(|error| {
        format!(
            "The picture is saved as File {}, but not on its record: {error}. Don't keep it again: `ticketd attachment link {} {record}` puts it there.",
            file.id, file.id
        )
    })?;
    Ok(file.id)
}

/// `nothing` says what did not happen.
fn not_asked(error: HostError, nothing: &str) -> Refused {
    match error {
        HostError::QuestionQueueFull => Refused::new(
            "question_queue_full",
            "This Chat already has eight open questions. Wait for an open question to be answered before asking again.",
        ),
        HostError::ApprovalPromptNotSaved(_) | HostError::StorageFailed(_) => {
            no_question(&ReadError::APPROVAL_NOT_SAVED)
        }
        HostError::InteractionExpired => Refused::new(
            "question_over",
            format!("The question ran out before the person answered it. {nothing}"),
        ),
        _ => no_question(&ReadError::APPROVAL_UNAVAILABLE),
    }
}

impl From<Refused> for BridgeFailure {
    fn from(Refused { code, why }: Refused) -> Self {
        Self::coded(code, why)
    }
}

pub(crate) fn start(app: &AppHandle) -> Result<Arc<AgentBrowsers>, tauri::Error> {
    let tauri::async_runtime::RuntimeHandle::Tokio(runtime) = tauri::async_runtime::handle();
    let _runtime = runtime.enter();
    let launcher = std::env::current_exe()?;
    let folder = app.path().app_cache_dir()?.join("agent-browsers");
    let data = app.path().app_local_data_dir()?;
    let sites = Sites::load(&data);
    let programs = programs(&data);
    follow_settings(app, sites.subscribe(), programs.clone());
    follow_switch(programs.as_ref(), sites.now().on, false);
    let browsers = Arc::new(AgentBrowsers {
        jobs: BrowserJobs::start(Setup {
            programs: programs.clone(),
            launcher,
            folder,
            allowed: sites.subscribe(),
            never: Some(std::process::id()),
            is_locked: Box::new(is_locked()),
        }),
        sites,
        viewers: Mutex::default(),
        handed_back: tokio::sync::Mutex::default(),
        programs,
        turning: Mutex::default(),
    });
    let mut views = browsers.jobs.browsers();
    let window = app.clone();
    tauri::async_runtime::spawn(async move {
        while views.changed().await.is_ok() {
            let now = views.borrow_and_update().clone();
            if let Err(error) = window.emit_to("main", CHANGED, now) {
                tracing::warn!(%error, "could not show the agents' browsers");
            }
        }
    });
    Ok(browsers)
}

/// No release offers the programs yet, so nobody can turn Browser Use on there. A development build takes
/// them from the folder that its environment names, and with `fetch` downloads them as a release will.
#[cfg(debug_assertions)]
fn programs(data: &Path) -> Option<Source> {
    let named = std::env::var_os("TICKETD_BROWSER_USE_PROGRAMS")?;
    Some(if named == "fetch" {
        let root = data.join("agent-browser-program");
        Source::Install(ticketd_browser_use::Install::new(&root))
    } else {
        Source::Folder(named.into())
    })
}

#[cfg(not(debug_assertions))]
fn programs(_data: &Path) -> Option<Source> {
    None
}

/// Fetches what is missing while Browser Use is on, and stops a download when it is off. This is the
/// only way to a download: nothing that an agent asks starts one. `clicked` is false at a start of the app,
/// which leaves a browser that it can't read where it is.
fn follow_switch(programs: Option<&Source>, on: bool, clicked: bool) {
    if let Some(Source::Install(install)) = programs {
        match (on, clicked) {
            (true, true) => install.fetch(),
            (true, false) => install.resume(),
            (false, _) => install.cancel(),
        }
    }
}

/// Whether agents hear of the browser.
fn offered(allowed: &Allowed, programs: Option<&Source>) -> bool {
    allowed.on && programs.is_some_and(|programs| programs.state() == InstallState::Ready)
}

/// A development build may run where nobody watches, for its own checks.
fn is_locked() -> impl Fn() -> bool + Send + Sync + 'static {
    let watched =
        !cfg!(debug_assertions) || std::env::var_os("TICKETD_BROWSER_USE_UNWATCHED").is_none();
    let locked = ticketd_browser_use::computer_is_locked();
    move || watched && locked()
}

/// Tells the window and the running Chats what the person allows now, and how far the programs are.
fn follow_settings(
    app: &AppHandle,
    mut allowed: watch::Receiver<Allowed>,
    programs: Option<Source>,
) {
    let mut download = match &programs {
        Some(Source::Install(install)) => Some(install.state()),
        _ => None,
    };
    let first = offered(&allowed.borrow(), programs.as_ref());
    OFFERED.store(first, Ordering::Relaxed);
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            tokio::select! {
                changed = allowed.changed() => if changed.is_err() { break },
                () = next(&mut download) => {}
            }
            let now = allowed.borrow_and_update().clone();
            let settings = AgentBrowserSettings::new(programs.as_ref(), &now);
            let offered = offered(&now, programs.as_ref());
            let changed = OFFERED.swap(offered, Ordering::Relaxed) != offered;
            if let Err(error) = app.emit_to("main", SETTINGS_CHANGED, settings) {
                tracing::warn!(%error, "could not show the agent browser settings");
            }
            // A running Chat reads its context again for its next Turn.
            if changed
                && let Some(chats) = app.try_state::<ChatBridge>()
                && let Some(host) = chats.chats().started_host()
            {
                for chat in host.live().keys() {
                    if let Err(error) = host.links_changed(chat).await {
                        tracing::warn!(%error, "could not give a Chat its new context");
                    }
                }
            }
        }
    });
}

/// The next change of the download. Waits for ever where nothing is downloaded.
async fn next(download: &mut Option<watch::Receiver<InstallState>>) {
    if let Some(download) = download
        && download.changed().await.is_ok()
    {
        return;
    }
    std::future::pending().await
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Clone, Debug, serde::Serialize)]
pub struct AgentBrowserSettings {
    /// False where ticketd has no browser for agents. The window shows nothing of this then.
    available: bool,
    on: bool,
    sites: Vec<AgentBrowserSite>,
    program: AgentBrowserProgram,
}

/// The browser that ticketd runs for agents.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Clone, Debug, serde::Serialize)]
pub struct AgentBrowserProgram {
    version: &'static str,
    /// The bytes of the whole download.
    #[cfg_attr(test, ts(type = "number"))]
    size: u64,
    state: InstallState,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Clone, Debug, serde::Serialize)]
pub struct AgentBrowserSite {
    origin: String,
    may: May,
    pictures: bool,
}

impl AgentBrowserSettings {
    fn new(programs: Option<&Source>, allowed: &Allowed) -> Self {
        Self {
            available: programs.is_some(),
            program: AgentBrowserProgram {
                version: BROWSER_VERSION,
                size: download_size(),
                state: programs.map_or(InstallState::Missing, Source::state),
            },
            on: allowed.on,
            sites: allowed
                .sites
                .iter()
                .map(|site| AgentBrowserSite {
                    origin: site.origin.clone(),
                    may: site.may,
                    pictures: site.pictures,
                })
                .collect(),
        }
    }
}

pub(crate) fn part(browsers: Arc<AgentBrowsers>, chats: Arc<Chats>) -> AppPart {
    AppPart::new(PART, move |caller, command| {
        let browsers = Arc::clone(&browsers);
        let chats = Arc::clone(&chats);
        async move {
            let action = match BrowserAction::from_command(&command) {
                Ok(action) => action,
                Err(Unreadable::OtherVersion) => {
                    return AppReply::error(
                        "version_mismatch",
                        "Update the ticketd CLI and desktop app to the same version.",
                    );
                }
                Err(Unreadable::Invalid) => {
                    return AppReply::error("invalid_request", "Malformed browser request.");
                }
            };
            let chat = caller.identity().chat_id.clone();
            let harness = tokio::task::spawn_blocking(move || {
                Ok::<_, ticketd_core::Error>(crate::open_workspace()?.chat(&chat)?.harness)
            });
            let Ok(Ok(harness)) = harness.await else {
                return AppReply::error(
                    "unavailable",
                    "ticketd could not read this Chat, so nothing was opened.",
                );
            };
            if let Some(refusal) = not_offered(&harness, !cfg!(debug_assertions)) {
                return refusal;
            }
            let turn = match caller.person_turn().await {
                Ok(turn) => turn,
                Err(error) => return AppReply::error(error.code(), error.to_string()),
            };
            let handed_back = match &turn.message_id {
                Some(message) => browsers.handed_back.lock().await.get(message).copied(),
                None => None,
            };
            let asker = InTurn {
                caller,
                turn,
                handed_back,
                browsers: Arc::clone(&browsers),
                chats,
            };
            let answer = browsers.jobs.answer(asker, command.id, action).await;
            match answer.code {
                None => AppReply::Success {
                    output: answer.text.into(),
                },
                Some(code) => AppReply::error(code, answer.text),
            }
        }
    })
}

/// The answer to every browser command of an agent app that this build doesn't offer the browser to.
fn not_offered(harness: &str, release: bool) -> Option<AppReply> {
    (!offered_in(harness, release)).then(|| {
        let name = crate::chat_view::harness_name(harness);
        AppReply::error(
            "not_offered",
            format!(
                "ticketd doesn't offer its browser in {name} yet, so nothing was opened. Use the project's own tools."
            ),
        )
    })
}

/// Closes them all, also a page that a person holds. More can open until [`shutdown`].
pub(crate) fn close_all(app: &AppHandle) {
    shutdown(app);
    cancel_shutdown(app);
}

/// Closes them all, and no other opens.
pub(crate) fn shutdown(app: &AppHandle) {
    if let Some(browsers) = app.try_state::<Arc<AgentBrowsers>>() {
        let end = browsers.jobs.end(Which::All, Ended::Quitting);
        let ended = tauri::async_runtime::block_on(async { tokio::time::timeout(QUIT, end).await });
        if ended.is_err() {
            tracing::warn!("the agents' browsers did not end in time");
        }
    }
}

pub(crate) fn cancel_shutdown(app: &AppHandle) {
    if let Some(browsers) = app.try_state::<Arc<AgentBrowsers>>() {
        browsers.jobs.reopen();
    }
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Clone, Debug, serde::Serialize)]
pub struct AgentBrowserPicture {
    #[cfg_attr(test, ts(type = "number"))]
    number: u64,
    /// A JPEG in base64. Absent when the last picture doesn't count any more.
    jpeg: Option<String>,
}

#[tauri::command]
fn agent_browser_settings(browsers: State<'_, Arc<AgentBrowsers>>) -> AgentBrowserSettings {
    browsers.settings()
}

/// Turns Browser Use on or off on this computer. Turning it on again retries a download that failed.
#[tauri::command]
async fn agent_browser_turn(
    browsers: State<'_, Arc<AgentBrowsers>>,
    on: bool,
) -> Result<AgentBrowserSettings, BridgeFailure> {
    let turned = browsers.turn(on, browsers.jobs.end_if_damaged()).await;
    turned.map_err(|error| {
        tracing::warn!(%error, "could not save the agent browser settings");
        BridgeFailure::coded(
            "not_saved",
            String::from(if on {
                "Browser Use stays off, because ticketd could not save that."
            } else {
                "Browser Use is off now, but ticketd could not save that. It may be on again after a restart."
            }),
        )
    })?;
    Ok(browsers.settings())
}

/// Takes an allowed site back.
#[tauri::command]
fn agent_browser_forget(
    browsers: State<'_, Arc<AgentBrowsers>>,
    origin: String,
) -> Result<AgentBrowserSettings, BridgeFailure> {
    browsers.sites.forget(&origin).map_err(|error| {
        tracing::warn!(%error, "could not save the agent browser settings");
        BridgeFailure::coded(
            "not_saved",
            "The site is removed now, but ticketd could not save that. It may be allowed again after a restart."
                .into(),
        )
    })?;
    Ok(browsers.settings())
}

#[tauri::command]
fn agent_browsers(browsers: State<'_, Arc<AgentBrowsers>>) -> Vec<BrowserView> {
    browsers.jobs.browsers().borrow().clone()
}

/// The pictures that an open question asks to keep, as PNG in base64.
#[tauri::command]
fn agent_browser_asked_pictures(
    browsers: State<'_, Arc<AgentBrowsers>>,
    request: Uuid,
) -> Vec<String> {
    let pictures = browsers.jobs.asked_pictures(request);
    pictures.iter().map(|png| STANDARD.encode(png)).collect()
}

/// Sends the pictures of one browser until the viewer is closed or the browser is gone. The next one goes out
/// when the last one was drawn, so a slow window never falls behind.
#[tauri::command]
async fn agent_browser_watch(
    browsers: State<'_, Arc<AgentBrowsers>>,
    window: Window,
    id: Uuid,
    viewer: Uuid,
    on_picture: Channel<AgentBrowserPicture>,
) -> Result<(), BridgeFailure> {
    let pictures = browsers
        .jobs
        .pictures(id)
        .ok_or_else(|| BridgeFailure::not_found("This browser is closed."))?;
    let drawn = watch::Sender::new(0);
    let last_drawn = drawn.subscribe();
    let watched = Watched {
        id,
        browsers: Arc::clone(&browsers),
        window,
        pictures: Some(pictures),
        look: tokio::time::interval(LOOK),
        open: drawn.subscribe(),
    };
    let browsers = Arc::clone(&browsers);
    browsers.viewers().insert(viewer, drawn);
    one_at_a_time(watched, Watched::next, last_drawn, |number, picture| {
        let jpeg = picture.map(|picture| picture.jpeg.clone());
        on_picture
            .send(AgentBrowserPicture { number, jpeg })
            .is_ok()
    })
    .await;
    browsers.viewers().remove(&viewer);
    Ok(())
}

/// One browser in one window.
struct Watched {
    id: Uuid,
    browsers: Arc<AgentBrowsers>,
    window: Window,
    /// `None` while nobody can see the window, so that no picture is taken.
    pictures: Option<Pictures>,
    look: Interval,
    /// Ends with the viewer.
    open: watch::Receiver<u64>,
}

impl Watched {
    /// `None` when the viewer was closed or the browser is gone.
    async fn next(mut self) -> Option<(Self, Option<Arc<Picture>>)> {
        loop {
            tokio::select! {
                () = closed(&mut self.open) => return None,
                // WebView2 doesn't tell a page that its window is minimized. A person who holds the page keeps
                // it meanwhile: without a picture it would count as let go.
                _ = self.look.tick() => {
                    if !is_in_view(&self.window).await && !self.is_held() {
                        self.pictures = None;
                    } else if self.pictures.is_none() {
                        self.pictures = Some(self.browsers.jobs.pictures(self.id)?);
                    }
                }
                picture = async { self.pictures.as_mut()?.next().await }, if self.pictures.is_some() => {
                    return picture.map(|picture| (self, picture));
                }
            }
        }
    }

    /// By the person.
    fn is_held(&self) -> bool {
        let views = self.browsers.jobs.browsers();
        let views = views.borrow();
        (views.iter()).any(|view| view.id == self.id && view.holder == Holder::Person)
    }
}

/// Numbers and sends what comes, the next one only when the viewer says it drew the last. What comes
/// meanwhile waits at its source, which keeps the newest only.
async fn one_at_a_time<S, T, F: Future<Output = Option<(S, T)>>>(
    mut source: S,
    next: impl Fn(S) -> F,
    mut drawn: watch::Receiver<u64>,
    mut send: impl FnMut(u64, T) -> bool,
) {
    let mut number = 0;
    while let Some((rest, picture)) = next(source).await {
        source = rest;
        number += 1;
        if !send(number, picture) {
            break;
        }
        let drawn = drawn.wait_for(|drawn| *drawn >= number);
        if !matches!(tokio::time::timeout(DRAWN, drawn).await, Ok(Ok(_))) {
            break;
        }
    }
}

async fn closed(drawn: &mut watch::Receiver<u64>) {
    while drawn.changed().await.is_ok() {}
}

/// The main thread answers, so no thread of the runtime waits for it.
async fn is_in_view(window: &Window) -> bool {
    let window = window.clone();
    let look =
        move || window.is_visible().unwrap_or(true) && !window.is_minimized().unwrap_or(false);
    tokio::task::spawn_blocking(look).await.unwrap_or(true)
}

#[tauri::command]
fn agent_browser_drawn(browsers: State<'_, Arc<AgentBrowsers>>, viewer: Uuid, number: u64) {
    if let Some(drawn) = browsers.viewers().get(&viewer) {
        drawn.send_replace(number);
    }
}

#[tauri::command]
fn agent_browser_unwatch(browsers: State<'_, Arc<AgentBrowsers>>, viewer: Uuid) {
    browsers.viewers().remove(&viewer);
}

/// Pause, take over, hand back, stop, or answer the page's question.
#[tauri::command]
async fn agent_browser_control(
    browsers: State<'_, Arc<AgentBrowsers>>,
    chats: State<'_, ChatBridge>,
    id: Uuid,
    control: Control,
) -> Result<(), BridgeFailure> {
    let Some(waits_for) = browsers.jobs.control(id, control).await? else {
        return Ok(());
    };
    let send = async {
        let view = browsers
            .jobs
            .browsers()
            .borrow()
            .iter()
            .find(|view| view.id == id)
            .cloned();
        let view = view.ok_or_else(|| BridgeFailure::not_found("This browser is closed."))?;
        chats
            .chats()
            .send_for_click(&view.chat, view.agent.as_deref(), HANDED_BACK)
            .await
            .map_err(|failure| BridgeFailure::coded(failure.code, failure.message))
    };
    let pause = async {
        let _ = browsers.jobs.control(id, Control::Pause).await;
    };
    start_the_next_turn(&browsers.handed_back, waits_for, send, pause).await
}

/// A hand back after the agent's Turn: a message has to start the next one. `send` sends it and returns
/// its ID. Neither runs until it is needed.
async fn start_the_next_turn(
    handed_back: &tokio::sync::Mutex<HashMap<String, Uuid>>,
    waits_for: Uuid,
    send: impl Future<Output = Result<String, BridgeFailure>>,
    pause: impl Future<Output = ()>,
) -> Result<(), BridgeFailure> {
    let mut handed_back = handed_back.lock().await;
    if handed_back.values().any(|known| *known == waits_for) {
        return Ok(());
    }
    match send.await {
        Ok(message) => {
            handed_back.insert(message, waits_for);
            Ok(())
        }
        Err(failure) => {
            // No Turn will come for it, so the page is the person's to decide on again.
            pause.await;
            Err(failure)
        }
    }
}

/// What a person does on the page while they hold it. `number` is the view's, so that a late one is
/// noticed.
#[tauri::command]
fn agent_browser_input(
    browsers: State<'_, Arc<AgentBrowsers>>,
    id: Uuid,
    number: u64,
    input: Input,
) -> Result<(), BridgeFailure> {
    Ok(browsers.jobs.input(id, number, &input)?)
}

command_family![
    agent_browser_settings,
    agent_browser_turn,
    agent_browser_forget: blocking,
    agent_browsers,
    agent_browser_asked_pictures,
    agent_browser_watch,
    agent_browser_drawn,
    agent_browser_unwatch,
    agent_browser_control,
    agent_browser_input,
];

impl AgentBrowsers {
    fn settings(&self) -> AgentBrowserSettings {
        AgentBrowserSettings::new(self.programs.as_ref(), &self.sites.now())
    }

    /// "On" first runs `clear`, which ends the browsers of a damaged pair and can take a while. "Off" pressed
    /// meanwhile wins.
    async fn turn(&self, on: bool, clear: impl Future<Output = ()>) -> io::Result<()> {
        let offs = *self.turning();
        if on {
            clear.await;
        }
        let mut turning = self.turning();
        if !on {
            *turning += 1;
        } else if *turning != offs {
            return Ok(());
        }
        let saved = self.sites.turn(on);
        follow_switch(self.programs.as_ref(), self.sites.now().on, true);
        saved
    }

    fn turning(&self) -> std::sync::MutexGuard<'_, u64> {
        self.turning.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn viewers(&self) -> std::sync::MutexGuard<'_, HashMap<Uuid, watch::Sender<u64>>> {
        self.viewers.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use ticketd_core::{ChatObservation, ChatOwner, ChatToolState, NewChat};

    use super::*;

    #[tokio::test]
    async fn a_hand_back_after_the_turn_sends_one_message_or_pauses_and_says_why() {
        let handed_back = tokio::sync::Mutex::default();
        let waits_for = Uuid::new_v4();
        let sent = std::cell::Cell::new(0);
        let paused = std::cell::Cell::new(0);
        let click = async |outcome: Result<&str, &str>| {
            let send = async {
                sent.set(sent.get() + 1);
                match outcome {
                    Ok(message) => Ok(message.to_owned()),
                    Err(why) => Err(BridgeFailure::not_found(why)),
                }
            };
            let pause = async { paused.set(paused.get() + 1) };
            start_the_next_turn(&handed_back, waits_for, send, pause).await
        };

        let failure = click(Err("The Chat is busy.")).await.unwrap_err();
        assert_eq!(failure.message, "The Chat is busy.");
        assert_eq!((sent.get(), paused.get()), (1, 1));
        assert!(handed_back.lock().await.is_empty());

        // The next click tries again, and a second one sends nothing more.
        for _ in 0..2 {
            assert!(click(Ok("message")).await.is_ok());
        }
        assert_eq!((sent.get(), paused.get()), (2, 1));
        assert_eq!(handed_back.lock().await.get("message"), Some(&waits_for));
    }

    #[tokio::test(start_paused = true)]
    async fn a_browser_use_pane_has_one_picture_on_its_way_and_gets_the_newest_next() {
        let (made, latest) = watch::channel(0);
        let (drawn, last_drawn) = watch::channel(0);
        let (sent, mut got) = tokio::sync::mpsc::unbounded_channel();
        let next = |mut latest: watch::Receiver<i32>| async move {
            latest.changed().await.ok()?;
            let newest = *latest.borrow_and_update();
            Some((latest, newest))
        };
        let sending = one_at_a_time(latest, next, last_drawn, |number, picture| {
            sent.send((number, picture)).is_ok()
        });
        let pane = async {
            made.send(1).unwrap();
            assert_eq!(got.recv().await, Some((1, 1)));
            for picture in 2..=4 {
                made.send(picture).unwrap();
            }
            tokio::time::sleep(DRAWN / 2).await;
            assert!(got.try_recv().is_err(), "sent before the last was drawn");
            drawn.send(1).unwrap();
            assert_eq!(got.recv().await, Some((2, 4)));
            // It never says that it drew this one.
            made.send(5).unwrap();
        };
        tokio::join!(sending, pane);
        assert!(
            got.try_recv().is_err(),
            "sent to a viewer that draws nothing"
        );
    }

    #[test]
    fn a_release_refuses_an_agent_app_that_has_not_passed_and_names_it() {
        assert_eq!(not_offered("codex", false), None);
        let Some(AppReply::Error { code, message }) = not_offered("codex", true) else {
            panic!("a release offered the browser to an agent app that has not passed");
        };
        assert_eq!(code, "not_offered");
        assert!(message.contains("in Codex yet"), "{message}");
        assert!(message.contains("project's own tools"), "{message}");
    }

    #[test]
    fn a_kept_picture_is_a_file_on_its_ticket_once() {
        let directory = tempfile::tempdir().unwrap();
        let mut workspace = Workspace::open(directory.path().join("workspace.sqlite3")).unwrap();
        let ticket = workspace.create_ticket("Check the save").unwrap();
        let on = KeepOn::Ticket(ticket.reference.clone());
        assert_eq!(
            record_name(&mut workspace, &on).unwrap(),
            format!("{} Check the save", ticket.reference)
        );

        let request = format!("browser-keep:{}:0", Uuid::new_v4());
        let save = |workspace: &mut Workspace| {
            save_picture(workspace, &request, "Save.png", b"\x89PNG\r\n\x1a\n", &on)
        };
        let file = save(&mut workspace).unwrap();
        // The same request gives the same File.
        assert_eq!(save(&mut workspace).unwrap(), file);
        let linked = workspace.ticket_attachments(&ticket.reference).unwrap();
        assert_eq!(linked.len(), 1);
        assert_eq!(linked[0].display_name, "Save.png");

        // Nobody is asked about a ticket in Trash. One that goes there while the question is open gets no
        // File, and the agent hears which one is there.
        workspace
            .set_trashed(&ticket.reference, true, None)
            .unwrap();
        record_name(&mut workspace, &on).unwrap_err();
        let late = format!("browser-keep:{}:0", Uuid::new_v4());
        let why = save_picture(&mut workspace, &late, "Late.png", b"late", &on).unwrap_err();
        let files = workspace.attachments(10, 0).unwrap();
        let late = files.iter().find(|file| file.display_name == "Late.png");
        let link = format!(
            "ticketd attachment link {} {}",
            late.unwrap().id,
            ticket.reference
        );
        assert!(why.contains(&link), "{why}");
        assert!(!why.contains("not saved"), "{why}");
    }

    #[test]
    fn a_question_names_the_chats_agent_also_when_a_sub_agent_asks() {
        let directory = tempfile::tempdir().unwrap();
        let mut workspace = Workspace::open(directory.path().join("workspace.sqlite3")).unwrap();
        let chat = workspace
            .create_chat(
                None,
                NewChat {
                    title: None,
                    harness: "codex".into(),
                    execution_folder: "/work/chat".into(),
                    folder_managed: false,
                    links: Vec::new(),
                },
            )
            .unwrap();
        let sub_agent = ChatObservation::SubAgentStarted {
            native_id: "child".into(),
            parent: None,
            tool_id: None,
            turn_id: None,
            native_run_id: Some("run".into()),
            background: false,
            payload: r#"{"description":"Check the login page"}"#.into(),
        };
        let asking = ChatObservation::Tool {
            tool_id: "step".into(),
            turn_id: None,
            owner: ChatOwner::SubAgent {
                native_id: "child".into(),
            },
            name: "Bash".into(),
            input: "ticketd browser open".into(),
            state: ChatToolState::Running,
            output: None,
        };
        workspace
            .record_chat_observations(&chat.id, vec![sub_agent, asking])
            .unwrap();
        let caller = AppCaller {
            chat_id: chat.id,
            participant_id: None,
            run_id: None,
            agent_id: None,
            advice_lead_chat_id: None,
            turn_id: None,
        };
        assert_eq!(asker_name(&workspace, &caller).unwrap(), "Codex");
    }
}
