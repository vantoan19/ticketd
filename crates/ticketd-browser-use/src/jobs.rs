//! Every browser that agents have now: who may have one, what the person was asked about it, how many run at
//! once, what each is asked, and what was answered.

use std::{
    collections::{HashMap, HashSet, VecDeque},
    path::PathBuf,
    pin::Pin,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU8, Ordering},
    },
    time::Duration,
};

use serde::{Deserialize, Serialize};
use ticketd_core::browser_use::{BrowserAction, KeepOn, KeepQuestion, LONGEST_WAIT_SECONDS};
use tokio::sync::{OnceCell, Semaphore, watch};
use uuid::Uuid;

use crate::{
    folder::sweep,
    install::{InstallState, Source},
    job::{Job, LOCK_AGAIN, Task, held, no_server},
    site::Site,
};
pub use crate::{
    holding::Holder,
    page::{Input, MouseAction, MouseButton, Picture},
};

/// Two pages side by side are what a person can follow.
const PLACES: usize = 2;

const KEPT_ANSWERS: usize = 50;

/// Closed browsers whose pane may still be open.
const KEPT_VIEWS: usize = 8;

/// Shorter than the command waits, so that the agent hears from ticketd and not from a time limit.
const LONGEST_ANSWER: Duration = Duration::from_secs(90);

pub struct Setup {
    /// Where the pinned programs come from. `None` when this build or system has none. Starting a
    /// download is the caller's part.
    pub programs: Option<Source>,
    /// A program that calls [`crate::launch_if_asked`] before anything else. The desktop passes itself.
    pub launcher: PathBuf,
    /// Each browser gets a folder of its own in here.
    pub folder: PathBuf,
    /// A change counts at once, also for a browser that is open.
    pub allowed: watch::Receiver<Allowed>,
    /// The process whose own pages no agent may open: ticketd.
    pub never: Option<u32>,
    /// Whether nobody can watch now. Asked once a second while a browser lives. The desktop passes
    /// [`crate::computer_is_locked`].
    pub is_locked: Box<dyn Fn() -> bool + Send + Sync>,
}

/// What the person allows now.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Allowed {
    pub on: bool,
    pub sites: Vec<AllowedSite>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AllowedSite {
    /// Such as `http://localhost:5173`.
    pub origin: String,
    pub may: May,
    /// Nothing on it matters, so an agent may change anything.
    pub throwaway: bool,
    /// The agent may get pictures of its pages.
    pub pictures: bool,
}

/// What the person's yes covers. It is saved with each site, so that a later version that can do more
/// doesn't widen an old yes by itself.
#[cfg_attr(
    feature = "desktop-bindings",
    derive(ts_rs::TS),
    ts(rename = "AgentBrowserMay")
)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum May {
    /// Read pages. A record of a throwaway site aside, nothing is saved.
    Look,
}

/// What the person answers when they are asked about a site.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// For this Agent in this Turn, this one site.
    ThisTask {
        pictures: bool,
    },
    /// The site is allowed on this computer from now on. It is in [`Setup::allowed`] by now.
    Always,
    No,
}

/// Who asks. One browser belongs to one Agent in one Chat.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Who {
    pub chat: String,
    /// The Agent that a person addressed in the Chat. `None` for the Chat's own.
    pub agent: Option<String>,
    /// Goes up with every Turn.
    pub turn: u64,
    /// The message that opened the Turn.
    pub message: Option<Uuid>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refused {
    pub code: &'static str,
    pub why: String,
}

impl Refused {
    pub fn new(code: &'static str, why: impl Into<String>) -> Self {
        Self {
            code,
            why: why.into(),
        }
    }
}

/// Someone who asks for something and may lose that right at any moment.
pub trait Asker: Clone + Send + Sync + 'static {
    fn who(&self) -> Who;

    /// Runs `effect` only if the right still holds, and lets nobody take it away meanwhile.
    fn while_allowed<T>(&self, effect: impl FnOnce() -> T) -> Result<T, Refused>;

    /// Finishes as soon as [`Asker::while_allowed`] would refuse.
    fn ended(&self) -> impl Future<Output = ()> + Send;

    /// Asks the person whether this agent may use `site`, such as `http://localhost:5173`, for
    /// `purpose`. `request` names the question. Dropping the future takes the question back.
    fn may_use(
        &self,
        request: Uuid,
        site: &str,
        purpose: &str,
    ) -> impl Future<Output = Result<Verdict, Refused>> + Send;

    /// Asks the person whether these pictures of `site` become Files `on` a Ticket or Plan.
    /// `request` names the question. Dropping the future takes the question back.
    fn may_keep(
        &self,
        request: Uuid,
        site: &str,
        pictures: usize,
        on: &KeepOn,
    ) -> impl Future<Output = Result<bool, Refused>> + Send;

    /// Saves one picture as a File on that record and returns the File's ID. Only after a yes.
    /// The same `request_id` saves no second File.
    fn keep(
        &self,
        request_id: String,
        name: String,
        png: Vec<u8>,
        on: &KeepOn,
    ) -> impl Future<Output = Result<String, Refused>> + Send;
}

type Verdicts = Pin<Box<dyn Future<Output = Result<Verdict, Refused>> + Send>>;
type Later<T> = Pin<Box<dyn Future<Output = Result<T, Refused>> + Send>>;

/// An asker of any type.
#[derive(Clone)]
pub(crate) struct Permit {
    pub(crate) who: Who,
    #[allow(clippy::type_complexity)]
    check: Arc<dyn Fn(&mut dyn FnMut()) -> Result<(), Refused> + Send + Sync>,
    ended: Arc<dyn Fn() -> Pin<Box<dyn Future<Output = ()> + Send>> + Send + Sync>,
    #[allow(clippy::type_complexity)]
    may_use: Arc<dyn Fn(Uuid, String, String) -> Verdicts + Send + Sync>,
    #[allow(clippy::type_complexity)]
    may_keep: Arc<dyn Fn(Uuid, String, usize, KeepOn) -> Later<bool> + Send + Sync>,
    #[allow(clippy::type_complexity)]
    keep: Arc<dyn Fn(String, String, Vec<u8>, KeepOn) -> Later<String> + Send + Sync>,
}

impl Permit {
    fn new(asker: impl Asker) -> Self {
        let ending = asker.clone();
        let asking = asker.clone();
        let keeping = asker.clone();
        let saving = asker.clone();
        Self {
            who: asker.who(),
            check: Arc::new(move |effect| asker.while_allowed(effect)),
            ended: Arc::new(move || {
                let asker = ending.clone();
                Box::pin(async move { asker.ended().await })
            }),
            may_use: Arc::new(move |request, site, purpose| {
                let asker = asking.clone();
                Box::pin(async move { asker.may_use(request, &site, &purpose).await })
            }),
            may_keep: Arc::new(move |request, site, pictures, on| {
                let asker = keeping.clone();
                Box::pin(async move { asker.may_keep(request, &site, pictures, &on).await })
            }),
            keep: Arc::new(move |request_id, name, png, on| {
                let asker = saving.clone();
                Box::pin(async move { asker.keep(request_id, name, png, &on).await })
            }),
        }
    }

    pub(crate) fn run<T>(&self, effect: impl FnOnce() -> T) -> Result<T, Refused> {
        let mut effect = Some(effect);
        let mut done = None;
        (self.check)(&mut || done = effect.take().map(|effect| effect()))?;
        done.ok_or_else(|| Refused::new("turn_over", "The Turn is over."))
    }

    pub(crate) async fn ended(&self) {
        (self.ended)().await;
    }
}

/// No answer to an agent is longer, whatever a page or a request puts into it.
const LONGEST_TEXT: usize = 16 * 1024;

/// What goes back to the agent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answer {
    /// `None` when the request did what it says. Otherwise it was refused, or nobody knows.
    pub code: Option<&'static str>,
    pub text: String,
}

/// The same inside this crate: ticketd's words and the page's stay apart, because the page's go when the
/// browser does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Told {
    pub code: Option<&'static str>,
    pub said: String,
    pub page: Option<String>,
}

impl Told {
    pub(crate) fn done(said: impl Into<String>) -> Self {
        Self {
            code: None,
            said: said.into(),
            page: None,
        }
    }

    /// The page's words go with its browser. The agent reads there why.
    fn lose_page(&mut self, why: Ended) {
        if self.page.take().is_some() {
            self.said = format!("{}\n\n{}", self.said, why.told().why);
        }
    }
}

impl From<Refused> for Told {
    fn from(Refused { code, why }: Refused) -> Self {
        Self {
            code: Some(code),
            said: why,
            page: None,
        }
    }
}

impl From<Told> for Answer {
    fn from(Told { code, said, page }: Told) -> Self {
        let mut text = match page {
            Some(page) => format!("{said}\n\n{page}"),
            None => said,
        };
        if text.len() > LONGEST_TEXT {
            const CUT: &str = "\n(The rest is cut off. `ticketd browser snapshot --find \"Save\"` reads only some lines.)";
            text.truncate(text.floor_char_boundary(LONGEST_TEXT - CUT.len()));
            // At the end of a line, so that no half line stands for a whole one.
            if let Some(end) = text.rfind('\n') {
                text.truncate(end);
            }
            text.push_str(CUT);
        }
        Self { code, text }
    }
}

/// Why a browser is gone.
#[cfg_attr(
    feature = "desktop-bindings",
    derive(ts_rs::TS),
    ts(rename = "AgentBrowserEnded")
)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Ended {
    /// The agent closed it, or opened another one instead.
    Closed,
    Stopped,
    TurnOver,
    /// Nobody used it for a while.
    Unused,
    Locked,
    /// ticketd quits, restarts or opens another Workspace.
    Quitting,
    /// The person no longer allows the site.
    NotAllowed,
    /// The site's server was restarted, replaced, or brings another build.
    SiteChanged,
    /// The browser or its driver failed.
    Failed,
    /// It never opened.
    NotOpened,
}

impl Ended {
    /// What the agent hears when it asks for a browser that is gone.
    pub(crate) fn told(self) -> Refused {
        let (code, why) = match self {
            Self::Closed => ("no_browser", "Your browser is closed. Open a page first."),
            Self::Stopped => (
                "stopped",
                "The person stopped your browser. Don't open another one in this Turn. Tell them how far you got and what is unclear.",
            ),
            Self::TurnOver => (
                "turn_over",
                "The Turn is over, and its browser went with it.",
            ),
            Self::Unused => (
                "no_browser",
                "Your browser closed because it was not used for a while. Open the page again if you still need it.",
            ),
            Self::Locked => (
                "stopped",
                "Windows was locked, so ticketd closed your browser. Don't open another one in this Turn. Tell the person how far you got.",
            ),
            Self::Quitting => (
                "stopped",
                "ticketd is closing, and your browser went with it.",
            ),
            Self::NotAllowed => (
                "not_allowed",
                "The person no longer allows this site. Don't reach it another way.",
            ),
            Self::SiteChanged => (
                "site_changed",
                "The site's server was restarted, replaced, or serves another build. Your browser is closed. Open the page again and look before you go on.",
            ),
            Self::Failed => (
                "browser_failed",
                "The browser stopped working and is closed. Open the page again and check what was saved before you go on.",
            ),
            Self::NotOpened => ("no_browser", "No browser is open. Open a page first."),
        };
        Refused::new(code, why)
    }

    /// Whether the same Turn may not have another one.
    fn is_final(self) -> bool {
        matches!(
            self,
            Self::Stopped | Self::Locked | Self::Quitting | Self::TurnOver
        )
    }
}

/// How far a browser is.
#[cfg_attr(
    feature = "desktop-bindings",
    derive(ts_rs::TS),
    ts(rename = "AgentBrowserStage")
)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    /// Two others run. It opens when one of them closes.
    Queued,
    Opening,
    Open,
    Ended(Ended),
}

/// What the person sees around the picture.
#[cfg_attr(
    feature = "desktop-bindings",
    derive(ts_rs::TS),
    ts(rename = "AgentBrowser")
)]
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct BrowserView {
    pub id: Uuid,
    pub chat: String,
    pub agent: Option<String>,
    pub stage: Stage,
    /// The address, without what is secret in it.
    pub address: String,
    pub title: String,
    pub build: Option<String>,
    /// What the agent says it checks.
    pub purpose: String,
    /// The one record it may change.
    pub record: Option<String>,
    /// This browser may only look: the site gets no change from it, also none of the person's.
    pub read_only: bool,
    /// The step that runs now, in the agent's own words and the page's.
    pub doing: Option<String>,
    pub holder: Holder,
    /// Handed back after the agent's Turn was over: the page waits for its next one.
    pub returning: bool,
    /// Goes with every input, so that a late one is noticed.
    #[cfg_attr(feature = "desktop-bindings", ts(type = "number"))]
    pub number: u64,
    /// When it closes by itself, in milliseconds since 1970. Only while the person holds it, and while it is
    /// queued: then this is when it gives up.
    #[cfg_attr(feature = "desktop-bindings", ts(type = "number | null"))]
    pub closes_at: Option<i64>,
    pub question: Option<PageQuestion>,
    /// False while no picture can come.
    pub live: bool,
}

#[cfg_attr(
    feature = "desktop-bindings",
    derive(ts_rs::TS),
    ts(rename = "AgentBrowserQuestion")
)]
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PageQuestion {
    pub kind: String,
    pub words: String,
}

pub struct BrowserJobs {
    inner: Arc<Inner>,
}

pub(crate) struct Inner {
    pub(crate) setup: Setup,
    pub(crate) places: Arc<Semaphore>,
    views: watch::Sender<Vec<BrowserView>>,
    registry: Mutex<Registry>,
}

type Owner = (String, Option<String>);

#[derive(Default)]
struct Registry {
    /// Nothing opens any more.
    closed: bool,
    jobs: HashMap<Owner, Arc<Job>>,
    /// How the last browser of each ended, and in which Turn.
    ends: HashMap<Owner, (u64, Ended)>,
    answers: HashMap<Owner, VecDeque<Kept>>,
    asked: HashMap<Owner, Asked>,
    /// The pictures of each open question about keeping them, by its request.
    shown: HashMap<Uuid, Arc<Vec<Vec<u8>>>>,
}

/// What the person was asked about in one Turn of an agent. A site's cell stays empty while its question
/// is open.
#[derive(Default)]
struct Asked {
    turn: u64,
    sites: Vec<(Site, Arc<OnceCell<Verdict>>)>,
    /// The pictures that the person said no to, by their browser and number.
    not_kept: HashSet<(Uuid, u32)>,
}

struct Kept {
    id: Uuid,
    /// The browser that the request found.
    job: Option<Uuid>,
    action: BrowserAction,
    answer: Pending,
}

/// The answer to one request, also while it is being made.
#[derive(Clone, Default)]
struct Pending {
    told: watch::Sender<Option<Told>>,
    /// Whether this request waits for a question to the person: [`NOT_ASKING`], [`ASKING`] or [`SAID_ASKED`].
    asking: Arc<AtomicU8>,
    /// The question is about keeping pictures, not about a site.
    keeps: bool,
}

const NOT_ASKING: u8 = 0;
const ASKING: u8 = 1;
/// A command has heard that the person hasn't answered, so a yes opens nothing by itself any more.
const SAID_ASKED: u8 = 2;

enum Found {
    None,
    Job(Arc<Job>),
}

impl BrowserJobs {
    /// Needs a Tokio runtime around it, and starts no browser.
    pub fn start(setup: Setup) -> Self {
        let inner = Arc::new(Inner {
            setup,
            places: Arc::new(Semaphore::new(0)),
            views: watch::Sender::default(),
            registry: Mutex::default(),
        });
        let (places, folder) = (Arc::clone(&inner.places), inner.setup.folder.clone());
        tokio::spawn(async move {
            match sweep(&folder).await {
                Ok(0) => {}
                Ok(stayed) => tracing::warn!(stayed, "files of earlier agent browsers are left"),
                Err(error) => {
                    tracing::warn!(%error, "could not look for files of earlier agent browsers")
                }
            }
            // Nothing opens before the old files are gone.
            places.add_permits(PLACES);
        });
        inner.follow_allowed();
        Self { inner }
    }

    /// Does what an agent asks. `id` names the request: the same one again gets the same answer, and
    /// nothing is done twice.
    pub async fn answer(&self, asker: impl Asker, id: Uuid, mut action: BrowserAction) -> Answer {
        // The command takes no longer wait. Another program can ask for one.
        if let BrowserAction::Wait { seconds, .. } = &mut action {
            *seconds = (*seconds).min(LONGEST_WAIT_SECONDS);
        }
        let permit = Permit::new(asker);
        let owner = owner(&permit.who);
        let mut asked_as = id;
        let pending = match action {
            BrowserAction::Status => return Told::done(self.inner.status(&permit.who)).into(),
            BrowserAction::Result { id } => match self.inner.registry().earlier(&owner, id) {
                Some(pending) => {
                    asked_as = id;
                    pending
                }
                None => {
                    return Answer::from(Told::from(Refused::new(
                        "unknown_request",
                        "ticketd doesn't know a request with this ID. It keeps the last 50 until it closes.",
                    )));
                }
            },
            action => {
                let (pending, is_new) = match self.inner.registry().keep(&owner, id, &action) {
                    Ok(kept) => kept,
                    Err(refused) => return Told::from(refused).into(),
                };
                if is_new {
                    let inner = Arc::clone(&self.inner);
                    let answer = pending.clone();
                    let permit = permit.clone();
                    let owner = owner.clone();
                    // A task of its own: the answer is kept even when the command stops waiting.
                    tokio::spawn(async move {
                        let performing = Arc::clone(&inner);
                        let mut told = performing.perform(permit, action, &answer.asking).await;
                        // Under the lock that a browser's end also takes: the page's text isn't kept
                        // when it comes just after that, or after somebody took the page from the agent.
                        // The holder comes from `now`: the state's lock comes before this one.
                        let registry = inner.registry();
                        match registry.jobs.get(&owner) {
                            Some(job) if !job.is_over() => {
                                let holder = job.holder();
                                if holder != Holder::Agent && told.page.is_some() {
                                    told = held(holder).into();
                                }
                            }
                            over => {
                                let end = registry.ends.get(&owner).map(|(_, why)| *why);
                                let why = over.map(|job| job.why()).or(end);
                                told.lose_page(why.unwrap_or(Ended::Failed));
                            }
                        }
                        answer.told.send_replace(Some(told));
                    });
                }
                pending
            }
        };
        let mut told = pending.told.subscribe();
        let told = match tokio::time::timeout(LONGEST_ANSWER, told.wait_for(Option::is_some)).await
        {
            Ok(Ok(told)) => told.clone(),
            _ => None,
        };
        let Some(told) = told else {
            let said = pending.asking.compare_exchange(
                ASKING,
                SAID_ASKED,
                Ordering::SeqCst,
                Ordering::SeqCst,
            );
            if matches!(said, Ok(_) | Err(SAID_ASKED)) && pending.keeps {
                return Told::from(Refused::new(
                    "asked",
                    format!(
                        "The person hasn't answered yet whether to keep the pictures. Go on with other work. After a yes ticketd saves them by itself: don't ask again. Read the answer with `ticketd browser result {asked_as}`. The question ends with your Turn, and also if you close the browser or open another site."
                    ),
                ))
                .into();
            }
            if matches!(said, Ok(_) | Err(SAID_ASKED)) {
                return Told::from(Refused::new(
                    "asked",
                    format!(
                        "The person hasn't answered yet whether you may use this site. Go on with work that doesn't need the page. Read the answer later with `ticketd browser result {asked_as}`. The question ends with your Turn. A yes from now on opens nothing by itself: when the answer says that the site is allowed, open the page again."
                    ),
                ))
                .into();
            }
            return Told::from(Refused::new(
                "still_running",
                "This request is still running. Read its answer later with `ticketd browser result` and its ID. Don't send it again.",
            ))
            .into();
        };
        // The right may have ended while the answer was made. What was done stays true, the page doesn't
        // belong to the agent any more.
        permit
            .run(|| Answer::from(told.clone()))
            .unwrap_or_else(|_| Answer::from(Told { page: None, ..told }))
    }

    /// The pictures that the question `request` asks to keep, while it is open.
    pub fn asked_pictures(&self, request: Uuid) -> Vec<Vec<u8>> {
        let shown = self.inner.registry().shown.get(&request).cloned();
        shown.map(Arc::unwrap_or_clone).unwrap_or_default()
    }

    /// Every open browser, and the ones that closed lately.
    pub fn browsers(&self) -> watch::Receiver<Vec<BrowserView>> {
        self.inner.views.subscribe()
    }

    /// The live picture of one browser, for one viewer.
    pub fn pictures(&self, id: Uuid) -> Option<Pictures> {
        self.inner.job(id).ok().map(Pictures::of)
    }

    /// What a person does at the pane. A hand back returns the ID of a message when the agent's Turn is over:
    /// only the Turn that this message starts gets the page.
    pub async fn control(&self, id: Uuid, control: Control) -> Result<Option<Uuid>, Refused> {
        let job = self.inner.job(id)?;
        match control {
            Control::Pause => job.hold(Holder::Nobody)?,
            Control::TakeOver => job.hold(Holder::Person)?,
            Control::GiveBack => return job.give_back(),
            Control::Stop => {
                job.cut(Ended::Stopped);
                job.gone().await;
            }
            Control::Yes => job.answer_page(true)?,
            Control::No => job.answer_page(false)?,
        }
        Ok(None)
    }

    /// Passes on what the person does on the page, in the order of the calls and without waiting.
    /// `number` is the one that the pane showed when it happened.
    pub fn input(&self, id: Uuid, number: u64, input: &Input) -> Result<(), Refused> {
        self.inner.job(id)?.input(number, input)
    }

    /// Ends browsers. Their access is gone when this is first polled, their files when it returns.
    pub async fn end(&self, which: Which, why: Ended) {
        let jobs: Vec<Arc<Job>> = {
            let mut registry = self.inner.registry();
            if why == Ended::Quitting {
                registry.closed = true;
                // Another Workspace can count its Turns from the start again.
                registry.asked.clear();
            }
            registry
                .jobs
                .values()
                .filter(|job| match &which {
                    Which::One(id) => job.id == *id,
                    Which::Chat(chat) => job.who.chat == *chat,
                    Which::All => true,
                })
                .cloned()
                .collect()
        };
        for job in &jobs {
            job.cut(why);
        }
        for job in jobs {
            job.gone().await;
        }
    }

    /// Before a fetch replaces a damaged pair: Windows lets nobody remove a program that runs.
    pub async fn end_if_damaged(&self) {
        let programs = self.inner.setup.programs.as_ref();
        if programs.is_some_and(|programs| programs.state() != InstallState::Ready) {
            self.end(Which::All, Ended::Failed).await;
        }
    }

    /// Opens again after [`Ended::Quitting`], when ticketd stayed after all.
    pub fn reopen(&self) {
        self.inner.registry().closed = false;
    }
}

/// A browser takes pictures only while somebody holds one of these.
pub struct Pictures {
    job: Arc<Job>,
    /// `None` only while this is dropped.
    latest: Option<watch::Receiver<Option<Arc<Picture>>>>,
}

impl Pictures {
    fn of(job: Arc<Job>) -> Self {
        let mut latest = job.pictures();
        latest.mark_changed();
        job.viewers_changed();
        Self {
            job,
            latest: Some(latest),
        }
    }

    /// Waits for something new to show: a picture, or `Some(None)` when the last one doesn't count any more.
    /// A viewer that is slow gets only the newest. `None` when the browser is gone.
    pub async fn next(&mut self) -> Option<Option<Arc<Picture>>> {
        let latest = self.latest.as_mut()?;
        tokio::select! {
            biased;
            () = self.job.over() => None,
            changed = latest.changed() => {
                changed.ok()?;
                Some(latest.borrow_and_update().clone())
            }
        }
    }
}

impl Drop for Pictures {
    fn drop(&mut self) {
        self.latest = None;
        self.job.viewers_changed();
    }
}

/// What a person can do with a browser they see.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[cfg_attr(
    feature = "desktop-bindings",
    derive(ts_rs::TS),
    ts(rename = "AgentBrowserControl")
)]
#[serde(rename_all = "snake_case")]
pub enum Control {
    Pause,
    TakeOver,
    /// Resume after a pause, or hand back after taking over.
    GiveBack,
    Stop,
    /// The answer to a question of the page, while the person has control.
    Yes,
    No,
}

/// Which browsers to end.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Which {
    One(Uuid),
    Chat(String),
    All,
}

fn owner(who: &Who) -> Owner {
    (who.chat.clone(), who.agent.clone())
}

impl Registry {
    fn earlier(&self, owner: &Owner, id: Uuid) -> Option<Pending> {
        let kept = self.answers.get(owner)?.iter().find(|kept| kept.id == id)?;
        Some(kept.answer.clone())
    }

    fn asked_in(&mut self, owner: &Owner, turn: u64) -> Result<&mut Asked, Refused> {
        let asked = self.asked.entry(owner.clone()).or_default();
        if turn < asked.turn {
            return Err(Ended::TurnOver.told());
        }
        if turn > asked.turn {
            *asked = Asked {
                turn,
                ..Asked::default()
            };
        }
        Ok(asked)
    }

    /// Where the person's answer about `site` in this Turn is, or will be.
    fn question(
        &mut self,
        owner: &Owner,
        turn: u64,
        site: &Site,
    ) -> Result<Arc<OnceCell<Verdict>>, Refused> {
        let asked = self.asked_in(owner, turn)?;
        if let Some((_, cell)) = asked.sites.iter().find(|(known, _)| known == site) {
            return Ok(Arc::clone(cell));
        }
        let cell = Arc::default();
        asked.sites.push((site.clone(), Arc::clone(&cell)));
        Ok(cell)
    }

    /// Takes back every yes for a site that `taken` names. A no stays.
    fn forget_yes(&mut self, taken: impl Fn(&Site) -> bool) {
        for asked in self.asked.values_mut() {
            asked
                .sites
                .retain(|(site, cell)| matches!(cell.get(), Some(Verdict::No)) || !taken(site));
        }
    }

    /// Whether this Turn may not have another browser, or none opens at all.
    fn refuses(&self, owner: &Owner, turn: u64) -> Result<(), Refused> {
        if self.closed {
            return Err(Ended::Quitting.told());
        }
        match self.ends.get(owner) {
            Some((ended, why)) if *ended == turn && why.is_final() => Err(why.told()),
            _ => Ok(()),
        }
    }

    /// The place for the answer, and whether the request is new.
    #[allow(clippy::type_complexity)]
    fn keep(
        &mut self,
        owner: &Owner,
        id: Uuid,
        action: &BrowserAction,
    ) -> Result<(Pending, bool), Refused> {
        let job = self.jobs.get(owner).map(|job| job.id);
        let answers = self.answers.entry(owner.clone()).or_default();
        if let Some(kept) = answers.iter().find(|kept| kept.id == id) {
            return if kept.action == *action {
                Ok((kept.answer.clone(), false))
            } else {
                Err(Refused::new(
                    "other_request",
                    "This ID belongs to another request. Leave --id out to get a new one.",
                ))
            };
        }
        // An agent whose command was cut short asks again, while the person still looks at the question. Each
        // browser numbers its pictures from 1, so the same words mean another picture in the next one.
        let keeps = matches!(action, BrowserAction::Keep { .. });
        let same = |kept: &&Kept| kept.job == job && kept.action == *action;
        let open = (answers.iter().filter(same))
            .find(|kept| keeps && kept.answer.told.borrow().is_none())
            .map(|kept| kept.answer.clone());
        let is_new = open.is_none();
        let answer = open.unwrap_or_else(|| Pending {
            keeps,
            ..Pending::default()
        });
        if answers.len() == KEPT_ANSWERS {
            answers.pop_front();
        }
        answers.push_back(Kept {
            id,
            job,
            action: action.clone(),
            answer: answer.clone(),
        });
        Ok((answer, is_new))
    }

    /// Whether the person's yes for this one task still stands.
    fn has_yes(&self, owner: &Owner, turn: u64, site: &Site) -> bool {
        self.asked.get(owner).is_some_and(|asked| {
            let yes = |(known, cell): &(Site, Arc<OnceCell<Verdict>>)| {
                known == site && matches!(cell.get(), Some(Verdict::ThisTask { .. }))
            };
            asked.turn == turn && asked.sites.iter().any(yes)
        })
    }

    /// Text of a page doesn't outlive its browser, and isn't read again once somebody took the page from
    /// the agent. Such an answer then says why the browser ended, or who holds it.
    fn forget_pages(&mut self, owner: &Owner, now: Result<Holder, Ended>) {
        for kept in self.answers.get(owner).into_iter().flatten() {
            kept.answer.told.send_if_modified(|told| {
                let Some(told) = told.as_mut().filter(|told| told.page.is_some()) else {
                    return false;
                };
                match now {
                    Ok(holder) => *told = held(holder).into(),
                    Err(why) => told.lose_page(why),
                }
                true
            });
        }
    }
}

impl Inner {
    fn registry(&self) -> MutexGuard<'_, Registry> {
        self.registry.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The caller has the registry back before it asks the browser.
    fn job(&self, id: Uuid) -> Result<Arc<Job>, Refused> {
        let registry = self.registry();
        let job = registry.jobs.values().find(|job| job.id == id);
        job.cloned()
            .ok_or_else(|| Refused::new("no_browser", "This browser is closed."))
    }

    /// Taking a site back closes its browsers at once.
    fn follow_allowed(self: &Arc<Self>) {
        let inner = Arc::downgrade(self);
        let mut allowed = self.setup.allowed.clone();
        let mut before = allowed.borrow().clone();
        tokio::spawn(async move {
            while allowed.changed().await.is_ok() {
                let Some(inner) = inner.upgrade() else { return };
                let now = allowed.borrow_and_update().clone();
                let taken = |site: &Site| {
                    !now.on || before.rule(site).is_some() && now.rule(site).is_none()
                };
                let jobs: Vec<Arc<Job>> = {
                    let mut registry = inner.registry();
                    registry.forget_yes(taken);
                    registry.jobs.values().cloned().collect()
                };
                for job in jobs {
                    // A removed site closes also what was opened for one task.
                    if taken(job.site()) || !job.is_covered_by(&now) {
                        job.cut(Ended::NotAllowed);
                    }
                }
                before = now.clone();
            }
        });
    }

    /// Why nobody can have a browser now.
    fn unavailable(&self) -> Option<&'static str> {
        if self.setup.programs.is_none() {
            Some("Browser Use can't run here: this build or system has no browser for agents.")
        } else if !self.setup.allowed.borrow().on {
            Some("Browser Use is off. The person can turn it on in ticketd's Settings.")
        } else {
            None
        }
    }

    /// Where the pinned programs are, once they are there.
    pub(crate) fn programs(&self) -> Result<Source, Refused> {
        let missing = |why| Refused::new("no_programs", format!("Nothing was opened: {why}"));
        let Some(source) = &self.setup.programs else {
            return Err(missing("this build has no browser for agents.".to_owned()));
        };
        match source.waits() {
            None => Ok(source.clone()),
            Some(why) => Err(missing(why)),
        }
    }

    fn status(&self, who: &Who) -> String {
        if let Some(why) = self.unavailable() {
            return why.to_owned();
        }
        // The registry is free again before the browser is asked.
        let job = self.registry().jobs.get(&owner(who)).cloned();
        let job = job.filter(|job| !job.is_over());
        // A browser that is open stays, whatever became of the programs meanwhile.
        if job.is_none()
            && let Err(refused) = self.programs()
        {
            return refused.why;
        }
        let allowed = self.setup.allowed.borrow().clone();
        let mut said = String::from(match allowed.sites.len() {
            0 => {
                "Browser Use is on, but no site is allowed yet. Open a page of a site on this computer, and the person is asked."
            }
            _ => "Browser Use is on. For another site the person is asked. You can open these:",
        });
        for site in &allowed.sites {
            said.push_str("\n- ");
            said.push_str(&site.origin);
            if site.throwaway {
                said.push_str(" (throwaway: you may change anything)");
            }
        }
        said.push('\n');
        match job {
            Some(job) => said.push_str(&job.status(who.turn)),
            None => said.push_str("You have no browser open."),
        }
        said.push_str("\nIt is a fresh Chromium without the person's sign-ins, tabs or settings. It can't reach other addresses, download or upload. At most two agent browsers run at once.");
        said
    }

    async fn perform(
        self: Arc<Self>,
        permit: Permit,
        action: BrowserAction,
        asking: &AtomicU8,
    ) -> Told {
        let owner = owner(&permit.who);
        let found = match self.find(&permit) {
            Ok(found) => found,
            Err(refused) => return refused.into(),
        };
        match (action, found) {
            (BrowserAction::Close, Found::None) => Told::done("No browser is open."),
            (BrowserAction::Close, Found::Job(job)) => {
                if let Err(refused) = job.close(&permit) {
                    return refused.into();
                }
                if job.gone().await {
                    Told::done("Closed. The browser and its files are gone.")
                } else {
                    Told::done(
                        "Closed. Another program still holds a file of it, so ticketd deletes that one a little later.",
                    )
                }
            }
            (
                BrowserAction::Open {
                    address,
                    purpose,
                    record,
                    confirm,
                },
                found,
            ) => {
                let site = match self.address(&address) {
                    Ok(site) => site,
                    Err(refused) => return refused.into(),
                };
                let allowed = self.setup.allowed.borrow().clone();
                let rule = allowed.rule(&site).map(|rule| rule.throwaway);
                if record.is_some() && rule != Some(true) {
                    return Refused::new(
                        "read_only",
                        "Nothing was opened. You can only read this site. Leave --record out.",
                    )
                    .into();
                }
                let job = match &found {
                    Found::Job(job) => Some(job),
                    Found::None => None,
                };
                if let Some(job) = job
                    && !job.takes(&site, record.as_deref())
                    && job.holder() != Holder::Agent
                {
                    return held(job.holder()).into();
                }
                let (for_task, pictures) = match rule {
                    Some(_) => (false, false),
                    // The page that this agent's browser shows already.
                    None => match job
                        .filter(|job| job.site() == &site && job.is_covered_by(&allowed))
                    {
                        Some(job) => (true, job.task_pictures()),
                        None => match self.consent(&permit, &site, &purpose, job, asking).await {
                            Ok(Verdict::ThisTask { pictures }) => (true, pictures),
                            Ok(_) => (false, false),
                            Err(refused) => return refused.into(),
                        },
                    },
                };
                let task = Task {
                    site,
                    throwaway: rule == Some(true),
                    for_task,
                    pictures,
                    address,
                    purpose,
                    record,
                    confirm,
                };
                // Again: the person may have answered much later.
                match self.find(&permit) {
                    Ok(Found::Job(job)) => {
                        if job.takes(&task.site, task.record.as_deref()) {
                            return job.ask(permit, task.again()).await;
                        }
                        if let Err(refused) = job.close(&permit) {
                            return refused.into();
                        }
                        job.gone().await;
                    }
                    Ok(Found::None) => {}
                    Err(refused) => return refused.into(),
                }
                if let Err(refused) = self.unlocked(&permit).await {
                    return refused.into();
                }
                // With the right held, so that the Turn can't end between the check and the start.
                match permit
                    .run(|| self.open(&permit, task))
                    .and_then(|opened| opened)
                {
                    Ok((job, first)) => job.ask(permit, first).await,
                    Err(refused) => refused.into(),
                }
            }
            (BrowserAction::Keep { pictures, on, name }, Found::Job(job)) => {
                match self.keep(&permit, &job, pictures, on, name, asking).await {
                    Ok(said) => Told::done(said),
                    Err(refused) => refused.into(),
                }
            }
            (action, Found::Job(job)) => job.ask(permit, action).await,
            (_, Found::None) => {
                let ended = self.registry().ends.get(&owner).copied();
                ended.map_or(Ended::NotOpened, |(_, why)| why).told().into()
            }
        }
    }

    /// The browser this asker may use now.
    fn find(&self, permit: &Permit) -> Result<Found, Refused> {
        let job = self.registry().jobs.get(&owner(&permit.who)).cloned();
        match job {
            Some(job) if !job.is_over() => job.belongs_to(permit).map(|()| Found::Job(job)),
            _ => Ok(Found::None),
        }
    }

    /// The site of this address, while anybody can have a browser.
    fn address(&self, address: &str) -> Result<Site, Refused> {
        if let Some(why) = self.unavailable() {
            return Err(Refused::new("off", why));
        }
        Site::parse(address).map_err(|refused| Refused::new("not_allowed", format!("{refused}.")))
    }

    /// Refuses while nobody can watch, and for the rest of a Turn in which that was so.
    async fn unlocked(self: &Arc<Self>, permit: &Permit) -> Result<(), Refused> {
        if !self.is_locked().await {
            return Ok(());
        }
        let end = (permit.who.turn, Ended::Locked);
        self.registry().ends.insert(owner(&permit.who), end);
        Err(Ended::Locked.told())
    }

    async fn is_locked(self: &Arc<Self>) -> bool {
        let inner = Arc::clone(self);
        let locked = tokio::task::spawn_blocking(move || (inner.setup.is_locked)()).await;
        locked.unwrap_or(true)
    }

    /// Asks the person whether this agent may use a site that isn't allowed, unless they answered that
    /// in this Turn. Only a yes returns. `job` is the agent's open browser.
    async fn consent(
        self: &Arc<Self>,
        permit: &Permit,
        site: &Site,
        purpose: &str,
        job: Option<&Arc<Job>>,
        asking: &AtomicU8,
    ) -> Result<Verdict, Refused> {
        // Nobody is asked for what couldn't be opened after a yes.
        let owner = owner(&permit.who);
        permit.run(|| ())?;
        self.registry().refuses(&owner, permit.who.turn)?;
        self.unlocked(permit).await?;
        self.programs()?;
        let listening = site.clone();
        let server = tokio::task::spawn_blocking(move || listening.find_server())
            .await
            .map_err(|_| Ended::Failed.told())?
            .map_err(|error| no_server(site, error))?;
        if self.setup.never == Some(server.process()) {
            return Err(Refused::new(
                "not_allowed",
                "This address belongs to ticketd itself. No agent may open it.",
            ));
        }

        let cell = self.registry().question(&owner, permit.who.turn, site)?;
        let mut allowed = self.setup.allowed.clone();
        let mut rules = self.setup.allowed.clone();
        let stopped = async {
            if let Some(job) = job {
                job.over().await;
                if job.why().is_final() {
                    return job.why();
                }
            }
            std::future::pending().await
        };
        // What nothing announces: a lock, and a Stop of a browser that this agent opened meanwhile.
        let refused = async {
            loop {
                let refused = self.registry().refuses(&owner, permit.who.turn);
                if let Err(refused) = refused {
                    return refused;
                }
                if self.is_locked().await {
                    let end = (permit.who.turn, Ended::Locked);
                    self.registry().ends.insert(owner.clone(), end);
                    return Ended::Locked.told();
                }
                tokio::time::sleep(LOCK_AGAIN).await;
            }
        };
        asking.store(ASKING, Ordering::SeqCst);
        let verdict = tokio::select! {
            biased;
            () = permit.ended() => Err(Ended::TurnOver.told()),
            _ = allowed.wait_for(|allowed| !allowed.on) => Err(Refused::new("off", "Browser Use was turned off. Nothing was opened.")),
            // Allowed for good meanwhile, with the answer to another question or in Settings.
            _ = rules.wait_for(|allowed| allowed.rule(site).is_some()) => Ok(Verdict::Always),
            why = stopped => Err(why.told()),
            refused = refused => Err(refused),
            verdict = cell.get_or_try_init(|| {
                (permit.may_use)(Uuid::new_v4(), site.origin().to_owned(), purpose.to_owned())
            }) => verdict.copied(),
        };
        let gave_up = asking.swap(NOT_ASKING, Ordering::SeqCst) == SAID_ASKED;
        match verdict? {
            Verdict::No => Err(Refused::new(
                "not_allowed",
                "The person said no to this site. Don't ask for it again and don't reach it another way. Tell them what you couldn't check.",
            )),
            // The agent may be in the middle of other work with its browser by now.
            _ if gave_up => Err(Refused::new(
                "allowed",
                "The person allows this site. Nothing was opened, because you had gone on meanwhile. Open the page again if you still need it.",
            )),
            yes => Ok(yes),
        }
    }

    /// Asks the person, then saves the pictures that this browser took. The bytes are read and checked
    /// before the question, so that what is saved is what the person was asked about.
    async fn keep(
        self: &Arc<Self>,
        permit: &Permit,
        job: &Arc<Job>,
        mut numbers: Vec<u32>,
        on: KeepOn,
        name: Option<String>,
        asking: &AtomicU8,
    ) -> Result<String, Refused> {
        let mut seen = HashSet::new();
        numbers.retain(|number| seen.insert(*number));
        if numbers.is_empty() {
            return Err(Refused::new(
                "invalid_request",
                "Name at least one picture.",
            ));
        }
        let names = file_names(name.as_deref(), job.site().origin(), &numbers)?;
        let holding = permit.run(|| job.keeping())??;
        let (owner, turn) = (owner(&permit.who), permit.who.turn);
        let asked: Vec<_> = numbers.iter().map(|&number| (job.id, number)).collect();
        let said_no: Vec<String> = {
            let mut registry = self.registry();
            let not_kept = &registry.asked_in(&owner, turn)?.not_kept;
            let no = asked.iter().filter(|picture| not_kept.contains(picture));
            no.map(|(_, number)| number.to_string()).collect()
        };
        if !said_no.is_empty() {
            let said_no = said_no.join(" and ");
            return Err(Refused::new(
                "not_kept",
                format!(
                    "The person said not to keep picture {said_no}. Nothing was asked and nothing was saved. Leave it out, and don't add it another way."
                ),
            ));
        }
        let reading = Arc::clone(job);
        let pictures = tokio::task::spawn_blocking(move || {
            numbers
                .iter()
                .map(|&number| reading.picture_taken(number))
                .collect::<Result<Vec<_>, _>>()
        })
        .await
        .map_err(|_| Ended::Failed.told())??;

        let request = Uuid::new_v4();
        let pictures = Arc::new(pictures);
        self.registry().shown.insert(request, Arc::clone(&pictures));
        job.hold_open(true);
        asking.store(ASKING, Ordering::SeqCst);
        // Stop, a pause, a takeover and a site taken back all end the question, as the Turn does.
        let answer = tokio::select! {
            biased;
            () = permit.ended() => Err(Ended::TurnOver.told()),
            () = job.interrupted(holding) => Err(job.no_longer_the_agents()),
            answer = (permit.may_keep)(
                request,
                job.site().origin().to_owned(),
                pictures.len(),
                on.clone(),
            ) => answer,
        };
        // A yes counts also after the command gave up: it is about exactly these bytes.
        asking.store(NOT_ASKING, Ordering::SeqCst);
        job.hold_open(false);
        self.registry().shown.remove(&request);
        let pictures = Arc::unwrap_or_clone(pictures);
        if !answer? {
            self.registry()
                .asked_in(&owner, turn)?
                .not_kept
                .extend(asked);
            return Err(Refused::new(
                "not_kept",
                "The person said not to keep them. Nothing was saved. Don't ask again and don't add them another way.",
            ));
        }

        let mut kept: Vec<String> = Vec::new();
        for (index, (png, name)) in pictures.into_iter().zip(names).enumerate() {
            // Again right before each one.
            let saved = match permit.run(|| job.keeping()).and_then(|still| still) {
                Ok(still) if still == holding => {
                    let request_id = format!("{}:{index}", KeepQuestion::interaction_id(request));
                    (permit.keep)(request_id, name, png, on.clone()).await
                }
                Ok(_) => Err(job.no_longer_the_agents()),
                Err(refused) => Err(refused),
            };
            match saved {
                Ok(file) => kept.push(file),
                Err(refused) if kept.is_empty() => return Err(refused),
                Err(refused) => {
                    return Err(Refused::new(
                        refused.code,
                        format!(
                            "Saved as Files: {}. Then it failed: {}",
                            kept.join(", "),
                            refused.why
                        ),
                    ));
                }
            }
        }
        Ok(format!(
            "The person said yes. Saved as Files: {}.",
            kept.join(", ")
        ))
    }

    fn open(
        self: &Arc<Self>,
        permit: &Permit,
        task: Task,
    ) -> Result<(Arc<Job>, BrowserAction), Refused> {
        let owner = owner(&permit.who);
        let mut registry = self.registry();
        registry.refuses(&owner, permit.who.turn)?;
        // Again, now that nobody can take the site back unseen: that needs the registry to find the browser.
        self.address(&task.address)?;
        // An allowed site is never asked about.
        self.programs()?;
        if !task.for_task && self.setup.allowed.borrow().rule(&task.site).is_none() {
            return Err(Ended::NotAllowed.told());
        }
        // Turning Browser Use off takes a yes for one task back, also when it is on again by now.
        if task.for_task && !registry.has_yes(&owner, permit.who.turn, &task.site) {
            return Err(Ended::NotAllowed.told());
        }
        // Somebody who shares the proof may have been faster.
        if let Some(job) = registry.jobs.get(&owner)
            && !job.is_over()
        {
            return if job.takes(&task.site, task.record.as_deref()) {
                Ok((Arc::clone(job), task.again()))
            } else {
                Err(Refused::new(
                    "busy",
                    "Another program of this agent just opened a different page. Use one browser at a time.",
                ))
            };
        }
        let first = task.again();
        let job = Job::start(Arc::clone(self), permit.clone(), task);
        registry.jobs.insert(owner, Arc::clone(&job));
        Ok((job, first))
    }

    /// A browser lost its access. Called once for each.
    pub(crate) fn ended(&self, who: &Who, why: Ended) {
        let owner = owner(who);
        let mut registry = self.registry();
        registry.ends.insert(owner.clone(), (who.turn, why));
        registry.forget_pages(&owner, Err(why));
    }

    pub(crate) fn forget_pages(&self, who: &Who, held_by: Holder) {
        self.registry().forget_pages(&owner(who), Ok(held_by));
    }

    /// Nothing of a browser is left.
    pub(crate) fn gone(&self, job: &Arc<Job>) {
        let mut registry = self.registry();
        let owner = owner(&job.who);
        if registry
            .jobs
            .get(&owner)
            .is_some_and(|it| Arc::ptr_eq(it, job))
        {
            registry.jobs.remove(&owner);
        }
    }

    pub(crate) fn show(&self, view: BrowserView) {
        self.views.send_if_modified(|views| {
            match views.iter_mut().find(|it| it.id == view.id) {
                Some(shown) if *shown == view => return false,
                Some(shown) => *shown = view,
                None => views.push(view),
            }
            let is_over = |view: &BrowserView| matches!(view.stage, Stage::Ended(_));
            while views.iter().filter(|view| is_over(view)).count() > KEPT_VIEWS {
                if let Some(oldest) = views.iter().position(is_over) {
                    views.remove(oldest);
                }
            }
            true
        });
    }
}

/// What the Files are called. The name is also a file name for a moment.
fn file_names(name: Option<&str>, origin: &str, numbers: &[u32]) -> Result<Vec<String>, Refused> {
    let name = name.map(|name| name.strip_suffix(".png").unwrap_or(name).trim());
    if name.is_some_and(|name| {
        name.is_empty()
            || name.chars().count() > 100
            || name.starts_with('.')
            || name
                .chars()
                .any(|c| c.is_control() || "/\\:*?\"<>|".contains(c))
    }) {
        return Err(Refused::new(
            "invalid_request",
            "A name is up to 100 characters, without / \\ : * ? \" < > |.",
        ));
    }
    let site = origin
        .trim_start_matches("http://")
        .replace([':', '[', ']'], "-");
    Ok(numbers
        .iter()
        .map(|number| match name {
            Some(name) if numbers.len() == 1 => format!("{name}.png"),
            Some(name) => format!("{name} {number}.png"),
            None => format!("{site} picture {number}.png"),
        })
        .collect())
}

impl Allowed {
    pub(crate) fn rule(&self, site: &Site) -> Option<&AllowedSite> {
        self.sites
            .iter()
            .find(|rule| url::Url::parse(&rule.origin).is_ok_and(|url| site.covers(&url)))
    }
}
