//! Every browser that agents have now: who may have one, how many run at once, what each is asked, and what
//! was answered.

use std::{
    collections::{HashMap, VecDeque},
    path::PathBuf,
    pin::Pin,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use serde::{Deserialize, Serialize};
use ticketd_core::browser_use::BrowserAction;
use tokio::sync::{Semaphore, watch};
use uuid::Uuid;

use crate::{
    folder::sweep,
    job::{Job, Task},
    lock::Lock,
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
    /// The folder with the pinned programs. `None` when this build or system has none.
    pub programs: Option<PathBuf>,
    /// A program that calls [`crate::launch_if_asked`] before anything else. The desktop passes itself.
    pub launcher: PathBuf,
    /// Each browser gets a folder of its own in here.
    pub folder: PathBuf,
    /// A change counts at once, also for a browser that is open.
    pub allowed: watch::Receiver<Allowed>,
    /// The process whose own pages no agent may open: ticketd.
    pub never: Option<u32>,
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
    /// Nothing on it matters, so an agent may change anything.
    pub throwaway: bool,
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
}

/// An asker of any type.
#[derive(Clone)]
pub(crate) struct Permit {
    pub(crate) who: Who,
    #[allow(clippy::type_complexity)]
    check: Arc<dyn Fn(&mut dyn FnMut()) -> Result<(), Refused> + Send + Sync>,
    ended: Arc<dyn Fn() -> Pin<Box<dyn Future<Output = ()> + Send>> + Send + Sync>,
}

impl Permit {
    fn new(asker: impl Asker) -> Self {
        let ending = asker.clone();
        Self {
            who: asker.who(),
            check: Arc::new(move |effect| asker.while_allowed(effect)),
            ended: Arc::new(move || {
                let asker = ending.clone();
                Box::pin(async move { asker.ended().await })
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
        let text = match page {
            Some(page) => format!("{said}\n\n{page}"),
            None => said,
        };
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
    /// The step that runs now, in the agent's own words and the page's.
    pub doing: Option<String>,
    pub holder: Holder,
    /// Handed back after the agent's Turn was over: the page waits for its next one.
    pub returning: bool,
    /// Goes with every input, so that a late one is noticed.
    #[cfg_attr(feature = "desktop-bindings", ts(type = "number"))]
    pub number: u64,
    /// When it closes by itself, in milliseconds since 1970. Only while the person holds it.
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
    lock: Mutex<Lock>,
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
}

struct Kept {
    id: Uuid,
    action: BrowserAction,
    told: watch::Sender<Option<Told>>,
}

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
            lock: Mutex::default(),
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
    pub async fn answer(&self, asker: impl Asker, id: Uuid, action: BrowserAction) -> Answer {
        let permit = Permit::new(asker);
        let owner = owner(&permit.who);
        let told = match action {
            BrowserAction::Status => return Told::done(self.inner.status(&owner)).into(),
            BrowserAction::Result { id } => match self.inner.registry().earlier(&owner, id) {
                Some(told) => told,
                None => {
                    return Answer::from(Told::from(Refused::new(
                        "unknown_request",
                        "ticketd doesn't know a request with this ID. It keeps the last 50 until it closes.",
                    )));
                }
            },
            action => {
                let (told, is_new) = match self.inner.registry().keep(&owner, id, &action) {
                    Ok(kept) => kept,
                    Err(refused) => return Told::from(refused).into(),
                };
                if is_new {
                    let inner = Arc::clone(&self.inner);
                    let sender = told.clone();
                    let permit = permit.clone();
                    // A task of its own: the answer is kept even when the command stops waiting.
                    tokio::spawn(async move {
                        let told = inner.perform(permit, action).await;
                        sender.send_replace(Some(told));
                    });
                }
                told
            }
        };
        let mut told = told.subscribe();
        let told = match tokio::time::timeout(LONGEST_ANSWER, told.wait_for(Option::is_some)).await
        {
            Ok(Ok(told)) => told.clone(),
            _ => None,
        };
        let Some(told) = told else {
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
    fn earlier(&self, owner: &Owner, id: Uuid) -> Option<watch::Sender<Option<Told>>> {
        let kept = self.answers.get(owner)?.iter().find(|kept| kept.id == id)?;
        Some(kept.told.clone())
    }

    /// The place for the answer, and whether the request is new.
    #[allow(clippy::type_complexity)]
    fn keep(
        &mut self,
        owner: &Owner,
        id: Uuid,
        action: &BrowserAction,
    ) -> Result<(watch::Sender<Option<Told>>, bool), Refused> {
        let answers = self.answers.entry(owner.clone()).or_default();
        if let Some(kept) = answers.iter().find(|kept| kept.id == id) {
            return if kept.action == *action {
                Ok((kept.told.clone(), false))
            } else {
                Err(Refused::new(
                    "other_request",
                    "This ID belongs to another request. Leave --id out to get a new one.",
                ))
            };
        }
        if answers.len() == KEPT_ANSWERS {
            answers.pop_front();
        }
        let told = watch::Sender::new(None);
        answers.push_back(Kept {
            id,
            action: action.clone(),
            told: told.clone(),
        });
        Ok((told, true))
    }

    /// Text of a page doesn't outlive its browser.
    fn forget_pages(&mut self, owner: &Owner) {
        for kept in self.answers.get(owner).into_iter().flatten() {
            kept.told.send_if_modified(|told| {
                told.as_mut().is_some_and(|told| told.page.take().is_some())
            });
        }
    }
}

impl Inner {
    fn registry(&self) -> MutexGuard<'_, Registry> {
        self.registry.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Blocks for a few milliseconds.
    pub(crate) fn is_locked(&self) -> bool {
        let mut lock = self.lock.lock().unwrap_or_else(PoisonError::into_inner);
        lock.is_on()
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
        tokio::spawn(async move {
            while allowed.changed().await.is_ok() {
                let Some(inner) = inner.upgrade() else { return };
                let now = allowed.borrow_and_update().clone();
                let jobs: Vec<Arc<Job>> = inner.registry().jobs.values().cloned().collect();
                for job in jobs {
                    if !job.is_covered_by(&now) {
                        job.cut(Ended::NotAllowed);
                    }
                }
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

    fn status(&self, owner: &Owner) -> String {
        if let Some(why) = self.unavailable() {
            return why.to_owned();
        }
        let allowed = self.setup.allowed.borrow().clone();
        let mut said = String::from(match allowed.sites.len() {
            0 => {
                "Browser Use is on, but no site is allowed yet. The person allows sites in ticketd's Settings."
            }
            _ => "Browser Use is on. You can open these sites:",
        });
        for site in &allowed.sites {
            said.push_str("\n- ");
            said.push_str(&site.origin);
            if site.throwaway {
                said.push_str(" (throwaway: you may change anything)");
            }
        }
        // The registry is free again before the browser is asked.
        let job = self.registry().jobs.get(owner).cloned();
        let open = job.filter(|job| !job.is_over()).map(|job| job.view());
        match open {
            Some(view) => {
                said.push_str("\nYours shows ");
                said.push_str(&view.address);
                said.push('.');
            }
            None => said.push_str("\nYou have no browser open."),
        }
        said.push_str("\nIt is a fresh Chromium without the person's sign-ins, tabs or settings. It can't reach other addresses, download or upload. At most two agent browsers run at once.");
        said
    }

    async fn perform(self: Arc<Self>, permit: Permit, action: BrowserAction) -> Told {
        let owner = owner(&permit.who);
        let found = match self.find(&permit) {
            Ok(found) => found,
            Err(refused) => return refused.into(),
        };
        match (action, found) {
            (BrowserAction::Close, Found::None) => Told::done("No browser is open."),
            (BrowserAction::Close, Found::Job(job)) => {
                job.cut(Ended::Closed);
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
                let task = match self.site(&address) {
                    Ok((site, throwaway)) => Task {
                        site,
                        throwaway,
                        address,
                        purpose,
                        record,
                        confirm,
                    },
                    Err(refused) => return refused.into(),
                };
                if let Found::Job(job) = found {
                    if job.takes(&task) {
                        return job.ask(permit, task.again()).await;
                    }
                    job.cut(Ended::Closed);
                    job.gone().await;
                }
                match self.open(&permit, task) {
                    Ok((job, first)) => job.ask(permit, first).await,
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

    /// The allowed site of this address, and whether anything on it may be changed.
    fn site(&self, address: &str) -> Result<(Site, bool), Refused> {
        if let Some(why) = self.unavailable() {
            return Err(Refused::new("off", why));
        }
        let allowed = self.setup.allowed.borrow().clone();
        let site = Site::parse(address)
            .map_err(|refused| Refused::new("not_allowed", format!("{refused}.")))?;
        match allowed.rule(&site) {
            Some(rule) => Ok((site, rule.throwaway)),
            None => Err(Refused::new(
                "not_allowed",
                format!(
                    "The person hasn't allowed http://{}. Ask them to allow it in ticketd's Settings. `ticketd browser status` lists what is allowed.",
                    site.authority()
                ),
            )),
        }
    }

    fn open(
        self: &Arc<Self>,
        permit: &Permit,
        task: Task,
    ) -> Result<(Arc<Job>, BrowserAction), Refused> {
        let owner = owner(&permit.who);
        let mut registry = self.registry();
        if registry.closed {
            return Err(Ended::Quitting.told());
        }
        // Again, now that nobody can take the site back unseen: that needs the registry to find the browser.
        self.site(&task.address)?;
        if let Some((turn, why)) = registry.ends.get(&owner)
            && *turn == permit.who.turn
            && why.is_final()
        {
            return Err(why.told());
        }
        // Somebody who shares the proof may have been faster.
        if let Some(job) = registry.jobs.get(&owner)
            && !job.is_over()
        {
            return if job.takes(&task) {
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
        registry.forget_pages(&owner);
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

impl Allowed {
    pub(crate) fn rule(&self, site: &Site) -> Option<&AllowedSite> {
        self.sites
            .iter()
            .find(|rule| url::Url::parse(&rule.origin).is_ok_and(|url| site.covers(&url)))
    }
}
