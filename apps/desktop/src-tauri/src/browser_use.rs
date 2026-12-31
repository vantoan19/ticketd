//! Joins the browsers of agents to the Chats that ask for them and to the window that shows them.
//! These are not the person's Browser tabs, see `browser`.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use tauri::{AppHandle, Emitter, Manager, State, ipc::Channel};
use ticketd_browser_use::{
    Allowed, Asker, BrowserJobs, BrowserView, Control, Ended, Input, Refused, Setup, Which, Who,
};
use ticketd_chat_host::{CallerAdmission, PersonTurn};
use ticketd_core::{
    app_channel::AppReply,
    browser_use::{BrowserAction, PART, Unreadable},
};
use tokio::sync::watch;
use uuid::Uuid;

use crate::{BridgeFailure, app_channel::AppPart, chat_commands::ChatBridge};

const CHANGED: &str = "agent-browsers-changed";

/// A viewer that draws nothing for this long is gone: the window was reloaded, or it hangs.
const DRAWN: Duration = Duration::from_secs(5);

/// Quitting waits this long for the browsers. What is left ends with ticketd, and its files at the next
/// start.
const QUIT: Duration = Duration::from_secs(5);

/// What an agent reads when a person gives a page back after its Turn is over. The person sees it in the Chat
/// as their own message, because their click sent it.
const HANDED_BACK: &str = "The browser page is yours again. Look at it before you go on.";

pub(crate) struct AgentBrowsers {
    jobs: BrowserJobs,
    viewers: Mutex<HashMap<Uuid, watch::Sender<u64>>>,
    /// The messages of hand backs in the Chats, each with the one that its browser waits for. Locked while one
    /// is sent, because its Turn may ask for the page before we know the message's ID.
    handed_back: tokio::sync::Mutex<HashMap<String, Uuid>>,
}

/// An agent in the Turn that a person started.
#[derive(Clone)]
struct InTurn {
    caller: CallerAdmission,
    turn: PersonTurn,
    /// The hand back that started it.
    handed_back: Option<Uuid>,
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
    // Nothing changes it while ticketd runs until a person can allow a site (T-AX802).
    let (_, allowed) = watch::channel(allowed());
    let browsers = Arc::new(AgentBrowsers {
        jobs: BrowserJobs::start(Setup {
            programs: programs(),
            launcher,
            folder,
            allowed,
            never: Some(std::process::id()),
            is_locked: Box::new(is_locked()),
        }),
        viewers: Mutex::default(),
        handed_back: tokio::sync::Mutex::default(),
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

/// No release carries the programs yet, and nobody can turn Browser Use on. A development build takes both
/// from its environment.
#[cfg(debug_assertions)]
fn programs() -> Option<std::path::PathBuf> {
    std::env::var_os("TICKETD_BROWSER_USE_PROGRAMS").map(Into::into)
}

#[cfg(not(debug_assertions))]
fn programs() -> Option<std::path::PathBuf> {
    None
}

/// A development build may run where nobody watches, for its own checks.
fn is_locked() -> impl Fn() -> bool + Send + Sync + 'static {
    let watched =
        !cfg!(debug_assertions) || std::env::var_os("TICKETD_BROWSER_USE_UNWATCHED").is_none();
    let locked = ticketd_browser_use::computer_is_locked();
    move || watched && locked()
}

#[cfg(debug_assertions)]
fn allowed() -> Allowed {
    let site = std::env::var("TICKETD_BROWSER_USE_SITE").ok();
    Allowed {
        on: site.is_some(),
        sites: site
            .map(|origin| ticketd_browser_use::AllowedSite {
                origin,
                throwaway: false,
            })
            .into_iter()
            .collect(),
    }
}

#[cfg(not(debug_assertions))]
fn allowed() -> Allowed {
    Allowed::default()
}

pub(crate) fn part(browsers: Arc<AgentBrowsers>) -> AppPart {
    AppPart::new(PART, move |caller, command| {
        let browsers = Arc::clone(&browsers);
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
fn agent_browsers(browsers: State<'_, Arc<AgentBrowsers>>) -> Vec<BrowserView> {
    browsers.jobs.browsers().borrow().clone()
}

/// Sends the pictures of one browser until the viewer is closed or the browser is gone. The next one goes out
/// when the last one was drawn, so a slow window never falls behind.
#[tauri::command]
async fn agent_browser_watch(
    browsers: State<'_, Arc<AgentBrowsers>>,
    id: Uuid,
    viewer: Uuid,
    on_picture: Channel<AgentBrowserPicture>,
) -> Result<(), BridgeFailure> {
    let mut pictures = browsers
        .jobs
        .pictures(id)
        .ok_or_else(|| BridgeFailure::not_found("This browser is closed."))?;
    let drawn = watch::Sender::new(0);
    let mut last_drawn = drawn.subscribe();
    let browsers = Arc::clone(&browsers);
    browsers.viewers().insert(viewer, drawn);
    let mut number = 0;
    while let Some(picture) = tokio::select! {
        picture = pictures.next() => picture,
        // The viewer was closed.
        _ = closed(&mut last_drawn) => None,
    } {
        number += 1;
        let jpeg = picture.map(|picture| picture.jpeg.clone());
        if on_picture
            .send(AgentBrowserPicture { number, jpeg })
            .is_err()
        {
            break;
        }
        let drawn = last_drawn.wait_for(|drawn| *drawn >= number);
        if !matches!(tokio::time::timeout(DRAWN, drawn).await, Ok(Ok(_))) {
            break;
        }
    }
    browsers.viewers().remove(&viewer);
    Ok(())
}

async fn closed(drawn: &mut watch::Receiver<u64>) {
    while drawn.changed().await.is_ok() {}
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
    // The agent's Turn is over, so a message has to start the next one.
    let mut handed_back = browsers.handed_back.lock().await;
    if handed_back.values().any(|known| *known == waits_for) {
        return Ok(());
    }
    let view = browsers
        .jobs
        .browsers()
        .borrow()
        .iter()
        .find(|view| view.id == id)
        .cloned();
    let view = view.ok_or_else(|| BridgeFailure::not_found("This browser is closed."))?;
    let sent = chats
        .chats()
        .send_for_click(&view.chat, view.agent.as_deref(), HANDED_BACK)
        .await;
    match sent {
        Ok(message) => {
            handed_back.insert(message, waits_for);
            Ok(())
        }
        Err(failure) => {
            // No Turn will come for it, so the page is the person's to decide on again.
            let _ = browsers.jobs.control(id, Control::Pause).await;
            Err(BridgeFailure::coded(failure.code, failure.message))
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
    agent_browsers,
    agent_browser_watch,
    agent_browser_drawn,
    agent_browser_unwatch,
    agent_browser_control,
    agent_browser_input,
];

impl AgentBrowsers {
    fn viewers(&self) -> std::sync::MutexGuard<'_, HashMap<Uuid, watch::Sender<u64>>> {
        self.viewers.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
