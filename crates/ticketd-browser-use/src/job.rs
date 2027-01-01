//! One browser of one agent, from its folder to its end. A single task does everything that takes time, one
//! step after the other. Taking access away waits for nothing: it closes both ways on the caller's thread.

use std::{
    collections::{BTreeMap, HashMap},
    io::Read,
    path::PathBuf,
    slice::from_ref,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use serde_json::json;
use sha2::{Digest, Sha256};
use ticketd_core::browser_use::{BrowserAction, Reference};
use tokio::sync::{OwnedSemaphorePermit, mpsc, oneshot, watch};
use uuid::Uuid;

use crate::{
    browser::{Browser, StartError},
    contract::{Contract, ContractError, read_contract},
    driver::{AgentBrowser, Driver, DriverError, LOADED_WITHIN, Step, StepReply},
    gate::Gate,
    holding::{GivenBack, Holder, Holding},
    install::Source,
    jobs::{Allowed, BrowserView, Ended, Inner, PageQuestion, Permit, Refused, Stage, Told, Who},
    line::{Line, LineError},
    outline::{Changes, Named, Numbers, Outline},
    page::{Answers, Input, Page, Picture, Seen, Unmet},
    picture::{Area, LONGEST_SIDE, finish},
    programs::Programs,
    proxy::{Blocked, Proxy, Writes},
    secrets::Secrets,
    site::{NoServer, Server, Site, Still},
};

/// Of each browser. The oldest goes.
const KEPT_PICTURES: u32 = 20;
/// Far above any picture that ticketd writes.
const LARGEST_PICTURE: u64 = 64 * 1024 * 1024;

/// How long a third browser waits for a place.
const QUEUE: Duration = Duration::from_secs(30);

/// Loading a page or reading it, which can take a busy computer long, and any other step.
const LOADING: Duration = Duration::from_secs(25);
const STEP: Duration = Duration::from_secs(10);

/// A look starts a program, so a page that didn't change is looked at only this often. A typed text, a frame
/// or a style changes without a word.
const LOOK_ANYWAY: Duration = Duration::from_secs(2);

/// How often a watched browser is asked whether it still answers, and how long it may take.
const ASK_AGAIN: Duration = Duration::from_secs(2);
const NO_ANSWER: Duration = Duration::from_secs(4);

/// How often ticketd looks whether Windows is locked.
pub(crate) const LOCK_AGAIN: Duration = Duration::from_secs(1);

/// How long the end of a program that just died may take to reach the gate.
const DYING: Duration = Duration::from_millis(200);

/// How long a page that the driver gave up on is asked whether it has loaded after all.
const ASK_LOADED: Duration = Duration::from_secs(1);

/// A pane that is only drawn anew is back sooner than this.
const PANE_GONE: Duration = Duration::from_secs(2);

/// More than an agent with a few helpers asks at once.
const WAITING: usize = 8;

/// What an answer aims for, and what it never passes. The rest of the text needs a few hundred bytes.
const SHORT: usize = 4 * 1024;
const LONG: usize = 15 * 1024;
/// Past this, the dialogs of a page are only counted.
const DIALOG_WORDS: usize = 4 * 1024;

/// What was asked for with `open`.
#[derive(Clone, Debug)]
pub(crate) struct Task {
    pub site: Site,
    pub throwaway: bool,
    /// The person allowed this site for one Turn only, so it isn't among the allowed ones.
    pub for_task: bool,
    /// The yes for this task covers pictures.
    pub pictures: bool,
    pub address: String,
    pub purpose: String,
    pub record: Option<String>,
    pub confirm: bool,
}

impl Task {
    pub(crate) fn again(&self) -> BrowserAction {
        BrowserAction::Open {
            address: self.address.clone(),
            purpose: self.purpose.clone(),
            record: self.record.clone(),
            confirm: self.confirm,
        }
    }
}

pub(crate) struct Job {
    pub(crate) id: Uuid,
    /// The Turn in here is the one that opened it. See [`State::permit`].
    pub(crate) who: Who,
    site: Site,
    throwaway: bool,
    for_task: bool,
    /// The yes for this task covers pictures.
    sees: bool,
    record: Option<String>,
    /// When it stops waiting for a place.
    waits_until: Instant,
    inner: Arc<Inner>,
    state: Mutex<State>,
    now: watch::Sender<Now>,
    requests: mpsc::Sender<Request>,
    pictures: watch::Sender<Option<Arc<Picture>>>,
    /// Whether all of it is gone, once that is known.
    gone: watch::Sender<Option<bool>>,
    /// The picture was lost and the agent hasn't looked at the page since.
    unsure: AtomicBool,
}

/// Never take the registry's lock before this one, and never ask a permit while holding it: a step takes
/// this lock inside its permit.
struct State {
    /// Of the Turn that has the browser now.
    permit: Permit,
    /// The latest later Turn that heard the page is still held.
    kept_out: Option<u64>,
    /// The secrets of the latest look, so that what the page changes by itself stays hidden too.
    secrets: Arc<Secrets>,
    /// The SHA-256 and the file of each picture that is still there. The agent can write in that
    /// folder, so only what matches is kept as a File.
    taken: BTreeMap<u32, (PathBuf, [u8; 32])>,
    /// Open questions about keeping pictures. An unused browser doesn't close over one.
    questions: usize,
    /// The address of the latest look, for `status`. `view` also follows the page between two looks.
    looked: Option<String>,
    holding: Holding,
    view: BrowserView,
    /// The ways to the page and from it. Gone as soon as the browser has lost its access.
    ways: Option<Ways>,
}

struct Ways {
    page: Arc<Page>,
    proxy: Arc<Proxy>,
    /// What this browser may change, whoever acts.
    writes: Writes,
    /// Only while an agent may act.
    gate: Option<Arc<Gate>>,
}

impl Ways {
    /// Opens and closes what belongs to the holder. What the last one had is gone when this returns.
    fn serve(&mut self, holder: Holder) {
        if holder != Holder::Agent
            && let Some(gate) = self.gate.take()
        {
            gate.close();
        }
        self.proxy.allow(match holder {
            Holder::Nobody => Writes::Nothing,
            Holder::Agent | Holder::Person => self.writes.clone(),
        });
        self.page.answer_with(match holder {
            Holder::Person => Answers::Person,
            Holder::Agent | Holder::Nobody => Answers::No,
        });
    }
}

/// What interrupts a step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Now {
    ended: Option<Ended>,
    holder: Holder,
    /// Also tells a pause that was taken back before anybody looked.
    number: u64,
}

struct Request {
    permit: Permit,
    action: BrowserAction,
    told: oneshot::Sender<Told>,
}

/// What the task of a browser owns. Nobody else may end or start any of it.
struct Room {
    source: Source,
    server: Server,
    contract: Option<Contract>,
    /// The status that the site answered instead of saying whether it has one.
    unread: Option<u16>,
    proxy: Arc<Proxy>,
    page: Arc<Page>,
    browser: Browser,
    /// With the number of the holding that it was made for.
    driver: Option<(Arc<Gate>, AgentBrowser, u64)>,
    /// The latest look. Only its references may be used.
    look: Outline,
    /// Whether the agent was told `look`. It wasn't before the first one, after a new driver, when the look
    /// was held back or when the step failed after it.
    known: bool,
    /// The latest look was held back, so it has no references.
    unchecked: bool,
    /// How many were told to the agent.
    looks: u32,
    /// When the request that is being handled came to its turn.
    asked: Instant,
    /// How many pictures were written.
    taken: u32,
    numbers: Numbers,
    /// Every secret seen so far, because a page can repeat one elsewhere.
    secrets: Secrets,
    /// How many blocked requests the agent has heard of.
    blocked: usize,
    /// The same for what Chromium refused.
    unmet: usize,
    /// Something was held back or refused while the page wasn't the agent's.
    meanwhile: bool,
    /// Another page was still open when the one that is told next was asked for.
    page_before: bool,
    /// The number of the holding that these and the page's questions are counted for.
    counted: u64,
    _place: OwnedSemaphorePermit,
}

impl Job {
    pub(crate) fn start(inner: Arc<Inner>, permit: Permit, task: Task) -> Arc<Self> {
        let (requests, waiting) = mpsc::channel(WAITING);
        let holding = Holding::new(Instant::now());
        let waits_until = Instant::now() + QUEUE;
        let who = permit.who.clone();
        let job = Arc::new(Self {
            id: Uuid::new_v4(),
            site: task.site.clone(),
            throwaway: task.throwaway,
            for_task: task.for_task,
            sees: task.pictures,
            record: task.record.clone(),
            waits_until,
            now: watch::Sender::new(Now {
                ended: None,
                holder: holding.holder(),
                number: holding.number(),
            }),
            requests,
            pictures: watch::Sender::default(),
            gone: watch::Sender::default(),
            unsure: AtomicBool::new(false),
            state: Mutex::new(State {
                permit: permit.clone(),
                kept_out: None,
                taken: BTreeMap::new(),
                questions: 0,
                secrets: Arc::default(),
                looked: None,
                view: BrowserView {
                    id: Uuid::nil(),
                    chat: who.chat.clone(),
                    agent: who.agent.clone(),
                    stage: Stage::Queued,
                    address: shown_address(&task.address, &Secrets::default()),
                    title: String::new(),
                    build: None,
                    purpose: task.purpose.clone(),
                    record: task.record.clone(),
                    read_only: false,
                    doing: None,
                    holder: holding.holder(),
                    returning: false,
                    number: holding.number(),
                    closes_at: in_milliseconds(waits_until),
                    question: None,
                    live: false,
                },
                holding,
                ways: None,
            }),
            who,
            inner,
        });
        job.change(|state| state.view.id = job.id);
        job.watch_turn(permit);
        job.watch_lock();
        tokio::spawn(Arc::clone(&job).run(task, waiting));
        job
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Changes something and shows it. After the end nothing changes any more.
    fn change(&self, change: impl FnOnce(&mut State)) {
        let mut state = self.state();
        if !self.is_over() {
            change(&mut state);
            self.show(&mut state);
        }
    }

    fn show(&self, state: &mut State) {
        let State { holding, view, .. } = state;
        view.holder = holding.holder();
        view.returning = holding.is_returning();
        view.number = holding.number();
        // While it is queued, this stays the end of the wait.
        if view.stage != Stage::Queued {
            view.closes_at = (view.holder != Holder::Agent)
                .then(|| in_milliseconds(holding.closes_at()))
                .flatten();
        }
        self.now.send_if_modified(|now| {
            now.holder = holding.holder();
            std::mem::replace(&mut now.number, holding.number()) != holding.number()
        });
        self.inner.show(view.clone());
    }

    /// What `status` says of this browser. The address is only for the Turn whose agent holds the page.
    pub(crate) fn status(&self, turn: u64) -> String {
        let mut state = self.state();
        // A later Turn that only asks this has heard of the page too, so a Stop is meant for it.
        if turn > state.permit.who.turn {
            state.kept_out = state.kept_out.max(Some(turn));
        }
        match state.holding.holder() {
            Holder::Agent if state.permit.who.turn == turn => {
                let shows = state.looked.as_deref().unwrap_or(self.site.origin());
                format!("Yours shows {shows}.")
            }
            Holder::Agent => "Yours belongs to another Turn.".to_owned(),
            Holder::Nobody => "The person has paused your browser.".to_owned(),
            Holder::Person => "The person has taken over your browser's page.".to_owned(),
        }
    }

    pub(crate) fn is_over(&self) -> bool {
        self.now.borrow().ended.is_some()
    }

    pub(crate) fn why(&self) -> Ended {
        self.now.borrow().ended.unwrap_or(Ended::Failed)
    }

    pub(crate) fn site(&self) -> &Site {
        &self.site
    }

    pub(crate) fn holder(&self) -> Holder {
        self.now.borrow().holder
    }

    /// Whether this browser can do another task without starting again.
    pub(crate) fn takes(&self, site: &Site, record: Option<&str>) -> bool {
        self.site == *site && self.record.as_deref() == record
    }

    /// Whether the person still allows what this browser does.
    pub(crate) fn is_covered_by(&self, allowed: &Allowed) -> bool {
        allowed.on
            && (self.for_task
                || allowed
                    .rule(&self.site)
                    .is_some_and(|rule| rule.throwaway || !self.throwaway))
    }

    pub(crate) fn task_pictures(&self) -> bool {
        self.sees
    }

    /// Whether the person allows the agent pictures of this site now.
    fn may_see(&self) -> bool {
        self.sees
            || (self.inner.setup.allowed.borrow().rule(&self.site))
                .is_some_and(|rule| rule.pictures)
    }

    /// Whether this Turn may use the browser. A later one may only after a hand back that it read.
    pub(crate) fn belongs_to(self: &Arc<Self>, permit: &Permit) -> Result<(), Refused> {
        let mut state = self.state();
        if state.permit.who.turn == permit.who.turn {
            return Ok(());
        }
        let message = permit.who.message;
        if !message.is_some_and(|message| state.holding.take_up(message, Instant::now())) {
            state.kept_out = Some(permit.who.turn);
            return Err(Refused::new(
                "held",
                "The person still holds the page of an earlier Turn. You get it back when they press Hand back.",
            ));
        }
        state.permit = permit.clone();
        self.hand_over(&mut state);
        drop(state);
        self.watch_turn(permit.clone());
        Ok(())
    }

    fn watch_turn(self: &Arc<Self>, permit: Permit) {
        let job = Arc::downgrade(self);
        let mut now = self.now.subscribe();
        tokio::spawn(async move {
            tokio::select! {
                () = permit.ended() => {}
                _ = now.wait_for(|now| now.ended.is_some()) => return,
            }
            let Some(job) = job.upgrade() else { return };
            let mut state = job.state();
            // A later Turn may have it by now.
            if state.permit.who.turn == permit.who.turn {
                // Only a page outlives its Turn. A wait for a place doesn't.
                if state.holding.turn_ended() && state.ways.is_some() {
                    job.show(&mut state);
                } else {
                    job.cut_with(&mut state, Ended::TurnOver);
                }
            }
        });
    }

    /// Nobody can watch while Windows is locked.
    fn watch_lock(self: &Arc<Self>) {
        let job = Arc::downgrade(self);
        tokio::spawn(async move {
            while let Some(job) = job.upgrade().filter(|job| !job.is_over()) {
                let inner = Arc::clone(&job.inner);
                let locked = tokio::task::spawn_blocking(move || (inner.setup.is_locked)()).await;
                if locked.unwrap_or(true) {
                    job.cut(Ended::Locked);
                }
                drop(job);
                tokio::time::sleep(LOCK_AGAIN).await;
            }
        });
    }

    /// Lets the new holder in and the last one out, and shows it.
    fn hand_over(&self, state: &mut State) {
        let holder = state.holding.holder();
        if let Some(ways) = &mut state.ways {
            ways.serve(holder);
        }
        self.show(state);
    }

    /// Takes the page from the agent, for a pause or for the person. When this returns, nothing that the agent
    /// asked for reaches the page any more.
    pub(crate) fn hold(&self, holder: Holder) -> Result<(), Refused> {
        let mut state = self.state();
        if self.is_over() {
            return Err(self.why().told());
        }
        state.holding.hold(holder, Instant::now());
        self.hand_over(&mut state);
        // What the agent read before isn't read again: `result` would give it now, or after the hand back.
        // After the hand over: an answer that is stored from now on sees the new holder and drops its text.
        self.inner.forget_pages(&self.who, state.holding.holder());
        Ok(())
    }

    /// Gives the page back to its agent. If the agent's Turn is over, only the Turn that a message with the
    /// returned ID starts will get it.
    pub(crate) fn give_back(&self) -> Result<Option<Uuid>, Refused> {
        // The Turn may have ended a moment ago. Asked without the state's lock, see [`State`].
        let permit = self.state().permit.clone();
        let turn_is_over = permit.run(|| ()).is_err();
        let mut state = self.state();
        if self.is_over() {
            return Err(self.why().told());
        }
        if turn_is_over && state.permit.who.turn == permit.who.turn {
            state.holding.turn_ended();
        }
        let given = state.holding.give_back(Instant::now());
        self.hand_over(&mut state);
        Ok(match given {
            GivenBack::ToAgent => None,
            GivenBack::AfterMessage(message) => Some(message),
        })
    }

    /// Passes on what the person does. The number says at which turn at the page it happened, so nothing that
    /// comes late counts.
    pub(crate) fn input(&self, number: u64, input: &Input) -> Result<(), Refused> {
        let mut state = self.state();
        // What comes after the end is late, not a failure to tell the person about.
        if self.is_over() || !state.holding.accepts_input(number, Instant::now()) {
            return Err(Refused::new(
                "not_yours",
                "You don't have control of this page.",
            ));
        }
        let ways = state.ways.as_ref().ok_or_else(|| self.why().told())?;
        ways.page.input(input).map_err(|_| Ended::Failed.told())
    }

    /// Answers a question of the page for the person who has control.
    pub(crate) fn answer_page(&self, yes: bool) -> Result<(), Refused> {
        let state = self.state();
        match &state.ways {
            Some(ways) if state.holding.holder() == Holder::Person => {
                ways.page.answer(yes);
                Ok(())
            }
            _ => Err(Refused::new(
                "not_yours",
                "You don't have control of this page.",
            )),
        }
    }

    /// Closes the browser for its agent, which only works while the page is the agent's.
    pub(crate) fn close(&self, permit: &Permit) -> Result<(), Refused> {
        // Under both locks, so that nobody takes the page between the look and the end.
        permit.run(|| {
            let mut state = self.state();
            match state.holding.holder() {
                Holder::Agent => {
                    self.cut_with(&mut state, Ended::Closed);
                    Ok(())
                }
                holder => Err(held(holder)),
            }
        })?
    }

    /// Takes all access away and waits for nothing. The programs and files go right after.
    pub(crate) fn cut(&self, why: Ended) {
        self.cut_with(&mut self.state(), why);
    }

    fn cut_with(&self, state: &mut State, why: Ended) {
        if self.is_over() {
            return;
        }
        if let Some(ways) = state.ways.take() {
            if let Some(gate) = &ways.gate {
                gate.close();
            }
            ways.proxy.cut();
        }
        self.now.send_modify(|now| now.ended = Some(why));
        self.pictures.send_replace(None);
        let view = &mut state.view;
        view.stage = Stage::Ended(why);
        view.doing = None;
        view.question = None;
        view.closes_at = None;
        view.live = false;
        let mut who = state.permit.who.clone();
        // A Stop is also meant for the Turn that asked for the page meanwhile: it gets no other browser.
        if why == Ended::Stopped {
            who.turn = state.kept_out.map_or(who.turn, |turn| turn.max(who.turn));
        }
        // Whoever sees the end finds the page's text gone.
        self.inner.ended(&who, why);
        self.inner.show(state.view.clone());
    }

    /// Returns when the programs and files are gone, and whether all of them are.
    pub(crate) async fn gone(&self) -> bool {
        let mut gone = self.gone.subscribe();
        match gone.wait_for(Option::is_some).await {
            Ok(all) => all.unwrap_or(false),
            Err(_) => false,
        }
    }

    pub(crate) fn pictures(&self) -> watch::Receiver<Option<Arc<Picture>>> {
        self.pictures.subscribe()
    }

    pub(crate) fn viewers_changed(self: &Arc<Self>) {
        let state = self.state();
        let watched = self.pictures.receiver_count() > 0;
        if let Some(ways) = &state.ways {
            ways.page.take_pictures(watched);
        }
        if !watched && state.holding.holder() == Holder::Person {
            drop(state);
            let job = Arc::clone(self);
            tokio::spawn(async move {
                tokio::time::sleep(PANE_GONE).await;
                let mut state = job.state();
                // Nobody can act on a page they don't see, and it never falls back to the agent.
                if job.pictures.receiver_count() == 0 && !job.is_over() {
                    state.holding.window_gone(Instant::now());
                    job.hand_over(&mut state);
                }
            });
        }
    }

    /// Finishes when the browser has lost its access.
    pub(crate) async fn over(&self) {
        let _ = self
            .now
            .subscribe()
            .wait_for(|now| now.ended.is_some())
            .await;
    }

    /// The number of the agent's turn at the page, while it has it. Counts as use of the browser, so
    /// that it doesn't close over an open question.
    pub(crate) fn keeping(&self) -> Result<u64, Refused> {
        let mut state = self.state();
        if self.is_over() {
            return Err(self.why().told());
        }
        match state.holding.holder() {
            Holder::Agent => {
                state.holding.touch(Instant::now());
                Ok(state.holding.number())
            }
            holder => Err(held(holder)),
        }
    }

    /// A question about this browser opened, or was closed.
    pub(crate) fn hold_open(&self, asked: bool) {
        let mut state = self.state();
        if asked {
            state.questions += 1;
        } else {
            state.questions -= 1;
        }
        state.holding.touch(Instant::now());
    }

    /// Why what was begun at an earlier number can't go on.
    pub(crate) fn no_longer_the_agents(&self) -> Refused {
        let now = *self.now.borrow();
        match (now.ended, now.holder) {
            (Some(why), _) => why.told(),
            (None, Holder::Agent) => Refused::new(
                "paused",
                "The person paused your browser meanwhile. Nothing was saved.",
            ),
            (None, holder) => held(holder),
        }
    }

    /// The picture as ticketd took it. Reads a file, so not on the runtime.
    pub(crate) fn picture_taken(&self, number: u32) -> Result<Vec<u8>, Refused> {
        let taken = self.state().taken.get(&number).cloned();
        let Some((file, digest)) = taken else {
            return Err(Refused::new(
                "no_picture",
                format!("This browser has no picture {number}. Nothing was saved."),
            ));
        };
        let mut png = Vec::new();
        std::fs::File::open(&file)
            .and_then(|file| file.take(LARGEST_PICTURE).read_to_end(&mut png))
            .ok()
            .filter(|_| Sha256::digest(&png)[..] == digest)
            .ok_or_else(|| {
                Refused::new(
                    "changed",
                    format!(
                        "Picture {number} isn't as ticketd took it, so nothing was saved. Take it again."
                    ),
                )
            })?;
        Ok(png)
    }

    /// Finishes when the agent may not go on with what it began at this number.
    pub(crate) async fn interrupted(&self, number: u64) {
        let _ = self
            .now
            .subscribe()
            .wait_for(|now| {
                now.ended.is_some() || now.holder != Holder::Agent || now.number != number
            })
            .await;
    }

    pub(crate) async fn ask(&self, permit: Permit, action: BrowserAction) -> Told {
        let (told, answer) = oneshot::channel();
        let request = Request {
            permit,
            action,
            told,
        };
        if let Err(mpsc::error::TrySendError::Full(_)) = self.requests.try_send(request) {
            return Refused::new(
                "busy",
                "Too many requests wait for this browser. Do one thing at a time.",
            )
            .into();
        }
        // Without an answer, the browser ended first.
        answer.await.unwrap_or_else(|_| self.why().told().into())
    }

    async fn run(self: Arc<Self>, task: Task, mut requests: mpsc::Receiver<Request>) {
        let all_gone = match self.open(&task).await {
            Ok(mut room) => {
                self.serve(&mut room, &mut requests).await;
                room.end().await
            }
            Err(refused) => {
                self.cut(Ended::NotOpened);
                if let Ok(first) = requests.try_recv() {
                    let _ = first.told.send(refused.into());
                }
                true
            }
        };
        self.gone.send_replace(Some(all_gone));
        self.inner.gone(&self);
    }

    /// Everything up to an empty browser that can reach the site and nothing else.
    async fn open(self: &Arc<Self>, task: &Task) -> Result<Room, Refused> {
        let place = tokio::select! {
            biased;
            () = self.over() => return Err(self.why().told()),
            place = tokio::time::timeout_at(
                self.waits_until.into(),
                Arc::clone(&self.inner.places).acquire_owned(),
            ) => place,
        };
        let Ok(Ok(place)) = place else {
            return Err(Refused::new(
                "no_place",
                "Two agent browsers are already open, and none closed within 30 seconds. Go on with something else and try again later.",
            ));
        };
        self.change(|state| state.view.stage = Stage::Opening);
        let setup = &self.inner.setup;
        let source = self.inner.programs()?;
        let programs = checked(&source).await?;
        let site = task.site.clone();
        let server = blocking(move || site.find_server())
            .await?
            .map_err(|error| no_server(&task.site, error))?;
        if setup.never == Some(server.process()) {
            return Err(Refused::new(
                "not_allowed",
                "This address belongs to ticketd itself. No agent may open it.",
            ));
        }
        let (contract, unread) = match read_contract(&server).await {
            Ok(contract) => (contract, None),
            // Its pages can still be read.
            Err(ContractError::Status(status)) => (None, Some(status)),
            Err(error) => {
                let why = match error {
                    ContractError::Broken(_) | ContractError::TooLarge => {
                        format!("The site has a ticketd file, but it can't be used: {error}.")
                    }
                    _ => format!("{error}. Check its server, then open the page again."),
                };
                return Err(Refused::new(
                    "site_unclear",
                    format!("Nothing was opened. {why}"),
                ));
            }
        };
        let writes = writes(task.record.as_deref(), task.throwaway, contract.as_ref())?;
        let failed = |what: &'static str| {
            move |error: &dyn std::fmt::Display| {
                tracing::warn!(%error, what, "could not open a browser for an agent");
                Refused::new("browser_failed", format!("Nothing was opened: {what}."))
            }
        };
        let proxy = Proxy::start(server.clone())
            .await
            .map_err(|error| failed("its way to the site could not be set up")(&error))?;
        if self.is_over() {
            return Err(self.why().told());
        }
        let browser = Browser::start(
            &programs,
            &setup.launcher,
            &setup.folder,
            proxy.address().port(),
            self.over(),
        )
        .await
        .map_err(|error| match error {
            StartError::Unwanted => self.why().told(),
            StartError::Refused => windows_refused("Nothing was opened", &error),
            error => failed("the browser did not start")(&error),
        })?;
        let watched = tokio::select! {
            biased;
            () = self.over() => Err(self.why().told()),
            page = tokio::time::timeout(STEP, Page::watch(browser.line(), self.pictures.clone())) => {
                match page {
                    Ok(page) => page.map_err(|error| failed("the browser did not answer")(&error)),
                    Err(late) => Err(failed("the browser did not answer")(&late)),
                }
            }
        };
        let page = match watched {
            Ok(page) => page,
            Err(refused) => {
                browser.end().await;
                return Err(refused);
            }
        };
        let room = Room {
            source,
            server,
            contract,
            unread,
            proxy: Arc::new(proxy),
            page: Arc::new(page),
            browser,
            driver: None,
            look: Outline::default(),
            known: false,
            unchecked: false,
            looks: 0,
            asked: Instant::now(),
            taken: 0,
            numbers: Numbers::default(),
            secrets: Secrets::default(),
            blocked: 0,
            unmet: 0,
            meanwhile: false,
            page_before: false,
            counted: 0,
            _place: place,
        };
        let open = {
            let mut state = self.state();
            let open = !self.is_over();
            if open {
                // Where only the site can refuse a save, ticketd doesn't say that none is possible.
                state.view.read_only = matches!(writes, Writes::Nothing);
                state.ways = Some(Ways {
                    page: Arc::clone(&room.page),
                    proxy: Arc::clone(&room.proxy),
                    writes,
                    gate: None,
                });
                state.view.build = room.build().map(str::to_owned);
                state.view.live = true;
                room.page.take_pictures(self.pictures.receiver_count() > 0);
                // Somebody may have paused it already.
                self.hand_over(&mut state);
            }
            open
        };
        if !open {
            room.end().await;
            return Err(self.why().told());
        }
        self.follow_page(&room);
        self.follow_feed(room.browser.line().clone());
        Ok(room)
    }

    /// Keeps what the person sees up to date, also in the middle of a step.
    fn follow_page(self: &Arc<Self>, room: &Room) {
        let job = Arc::downgrade(self);
        let mut seen = room.page.seen();
        let mut report = room.proxy.report();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    changed = seen.changed() => if changed.is_err() { return },
                    changed = report.changed() => if changed.is_err() { return },
                }
                let Some(job) = job.upgrade() else { return };
                let Seen {
                    address,
                    title,
                    question,
                    dialog,
                    crashed,
                } = seen.borrow_and_update().clone();
                let server = report.borrow_and_update().server;
                if let Some(ways) = &job.state().ways {
                    ways.proxy.hold(dialog);
                }
                if crashed {
                    job.cut(Ended::Failed);
                } else if server != Still::Same {
                    job.cut(Ended::SiteChanged);
                }
                // The page chooses how long these are, and Stop never waits for a page: so not under the lock.
                let secrets = Arc::clone(&job.state().secrets);
                let shown = (address.starts_with("http"))
                    .then(|| (shown_address(&address, &secrets), secrets.hide(&title)));
                job.change(|state| {
                    let view = &mut state.view;
                    if let Some((address, title)) = shown {
                        (view.address, view.title) = (address, title);
                    }
                    view.question = question.map(|question| PageQuestion {
                        kind: question.kind,
                        words: question.words,
                    });
                });
            }
        });
    }

    /// A picture of a page that doesn't change stays true for hours. One of a browser that no longer answers
    /// doesn't, so it is taken away until the browser is back.
    fn follow_feed(self: &Arc<Self>, line: Line) {
        let job = Arc::downgrade(self);
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(ASK_AGAIN).await;
                let Some(job) = job.upgrade() else { return };
                if job.is_over() {
                    return;
                }
                let watched = job.pictures.receiver_count() > 0;
                let asked = line.call(None, "Browser.getVersion", json!({}));
                // Nobody watches, so nothing is asked and what was known stays.
                let live = if watched {
                    matches!(tokio::time::timeout(NO_ANSWER, asked).await, Ok(Ok(_)))
                } else {
                    job.state().view.live
                };
                let page = job.state().ways.as_ref().map(|ways| ways.page.clone());
                if let Some(page) = page.filter(|_| watched && live) {
                    // Nobody else asks for a new title while a person holds the page.
                    page.refresh().await;
                }
                let was = job.state().view.live;
                if live != was {
                    // Nobody knows what happened to the page meanwhile.
                    if !live {
                        job.unsure.store(true, Ordering::Relaxed);
                    }
                    job.change(|state| state.view.live = live);
                    if let Some(ways) = &job.state().ways {
                        // Off takes the last picture away, on brings a fresh one.
                        ways.page.take_pictures(false);
                        ways.page
                            .take_pictures(live && job.pictures.receiver_count() > 0);
                    }
                }
            }
        });
    }

    async fn serve(&self, room: &mut Room, requests: &mut mpsc::Receiver<Request>) {
        let mut now = self.now.subscribe();
        loop {
            let Now { ended, number, .. } = *now.borrow_and_update();
            if ended.is_some() {
                return;
            }
            self.end_old_driver(room, number).await;
            let closes_at = self.state().holding.closes_at().into();
            let gate = room.driver.as_ref().map(|it| Arc::clone(&it.0));
            let request = tokio::select! {
                biased;
                // Nothing of the driver outlives it unseen: a second one of its kind is refused.
                () = died(gate.as_deref()) => {
                    self.cut(Ended::Failed);
                    return;
                }
                _ = now.changed() => continue,
                () = room.browser.line().gone() => {
                    self.cut(Ended::Failed);
                    return;
                }
                request = requests.recv() => match request {
                    Some(request) => request,
                    None => return,
                },
                () = tokio::time::sleep_until(closes_at) => {
                    let mut state = self.state();
                    if state.questions > 0 {
                        state.holding.touch(Instant::now());
                    }
                    // Somebody may have touched the page just now.
                    if state.holding.closes_at() <= Instant::now() {
                        self.cut_with(&mut state, Ended::Unused);
                    }
                    continue;
                }
            };
            let told = self.handle(room, &request.permit, request.action).await;
            let _ = request.told.send(told);
        }
    }

    async fn handle(&self, room: &mut Room, permit: &Permit, action: BrowserAction) -> Told {
        // Words that were never seen are no answer, also when the person cut the wait short.
        let waits = matches!(action, BrowserAction::Wait { expect: None, .. });
        let mut told = self.step(room, permit, action).await;
        // A wait that is over while the person still has the page is an answer, not a failure.
        if waits
            && !self.is_over()
            && self.now.borrow().holder != Holder::Agent
            && matches!(told.code, Some("paused" | "taken_over"))
        {
            told.code = None;
        }
        told
    }

    async fn step(&self, room: &mut Room, permit: &Permit, action: BrowserAction) -> Told {
        room.asked = Instant::now();
        if let Err(refused) = self.wait_for_the_page(room.browser.line(), &action).await {
            return refused.into();
        }
        self.change(|state| {
            state.view.stage = Stage::Open;
            state.view.doing = Some(doing(&action, &room.look));
            state.holding.touch(Instant::now());
        });
        let number = self.now.borrow().number;
        let told = tokio::select! {
            biased;
            () = self.interrupted(number) => None,
            told = room.perform(self, permit, action) => Some(told),
        };
        let told = match told {
            Some(told) => told.unwrap_or_else(Told::from),
            // The step stopped where it was. Its driver knows nothing useful any more.
            None => {
                self.end_driver(room).await;
                match self.now.borrow().ended {
                    Some(why) => why.told().into(),
                    None => held(self.now.borrow().holder).into(),
                }
            }
        };
        self.change(|state| {
            state.view.doing = None;
            state.holding.touch(Instant::now());
        });
        told
    }

    /// While a person holds the page, `wait` waits for it and everything else is refused.
    async fn wait_for_the_page(&self, line: &Line, action: &BrowserAction) -> Result<(), Refused> {
        let mut now = self.now.subscribe();
        let held_by = now.borrow().holder;
        if held_by == Holder::Agent {
            return Ok(());
        }
        if let BrowserAction::Wait { seconds, .. } = action {
            let back = now.wait_for(|now| now.ended.is_some() || now.holder == Holder::Agent);
            tokio::select! {
                biased;
                () = line.gone() => self.cut(Ended::Failed),
                _ = tokio::time::timeout(Duration::from_secs((*seconds).into()), back) => {}
            }
        }
        let Now { ended, holder, .. } = *self.now.borrow();
        match (ended, holder) {
            (Some(why), _) => Err(why.told()),
            (None, Holder::Agent) => Ok(()),
            (None, holder) => Err(held(holder)),
        }
    }

    /// A driver that was made before the page changed hands knows nothing any more, and its gate is shut.
    async fn end_old_driver(&self, room: &mut Room, number: u64) {
        if room.driver.as_ref().is_some_and(|it| it.2 != number) {
            self.end_driver(room).await;
        }
    }

    async fn end_driver(&self, room: &mut Room) {
        if let Some((gate, mut driver, _)) = room.driver.take() {
            gate.close();
            driver.end().await;
            if let Some(ways) = &mut self.state().ways {
                ways.gate = None;
            }
            room.numbers.forget();
            room.look = Outline::default();
            room.known = false;
            room.unchecked = false;
        }
    }
}

/// The browser and its driver are told apart only in the log: the person has to allow both.
fn windows_refused(so: &str, error: &dyn std::fmt::Display) -> Refused {
    tracing::warn!(%error, "Windows refused a program of the agent's browser");
    Refused::new(
        "browser_failed",
        format!(
            "{so}: Windows didn't let the browser start. A company policy or a virus scanner may block it. Tell the person."
        ),
    )
}

/// The pinned programs, read again after any change. Every start of one passes here.
async fn checked(source: &Source) -> Result<Programs, Refused> {
    let source = source.clone();
    blocking(move || source.programs()).await?.map_err(|error| {
        tracing::warn!(%error, "no browser for agents");
        Refused::new(
            "no_programs",
            format!("Nothing was opened: {error}. ticketd uses no other browser instead."),
        )
    })
}

/// Finishes when the driver died by itself. Never without a driver.
async fn died(gate: Option<&Gate>) {
    match gate {
        Some(gate) => gate.lost().await,
        None => std::future::pending().await,
    }
}

/// Time as the window knows it.
fn in_milliseconds(at: Instant) -> Option<i64> {
    let at = SystemTime::now() + at.saturating_duration_since(Instant::now());
    let since = at.duration_since(UNIX_EPOCH).ok()?;
    since.as_millis().try_into().ok()
}

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, Refused> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|_| Ended::Quitting.told())
}

/// What Chromium answers about a page, or nothing when it refuses or takes too long.
async fn within<T>(asked: impl Future<Output = Result<T, LineError>>) -> Option<T> {
    match tokio::time::timeout(STEP, asked).await {
        Ok(Ok(answer)) => Some(answer),
        Ok(Err(error)) => {
            tracing::info!(%error, "a picture of a page was held back");
            None
        }
        Err(late) => {
            tracing::info!(error = %late, "a picture of a page was held back");
            None
        }
    }
}

/// Why the agent may not go on. It holds the page again when a pause was taken back at once.
pub(crate) fn held(holder: Holder) -> Refused {
    match holder {
        Holder::Agent => Refused::new(
            "paused",
            "The person paused your browser and let you go on, so this step stopped where it was. Look again, old references don't count any more.",
        ),
        Holder::Person => Refused::new(
            "taken_over",
            "The person has taken over the page. You see nothing of it until they hand it back. `ticketd browser wait --seconds 15` waits for that. Then look again, old references don't count any more.",
        ),
        Holder::Nobody => Refused::new(
            "paused",
            "The person has paused your browser. `ticketd browser wait --seconds 15` waits until they let you go on. Then look again, old references don't count any more.",
        ),
    }
}

pub(crate) fn no_server(site: &Site, why: NoServer) -> Refused {
    let site = site.authority();
    Refused::new(
        "no_site",
        match why {
            NoServer::Nothing => format!(
                "Nothing answers at http://{site}. Start the project's own server first, then open the page again."
            ),
            NoServer::TwoPrograms => format!(
                "Two different programs answer at http://{site}, so ticketd can't tell which one is meant. Stop one of them, or use 127.0.0.1 or [::1] instead of localhost."
            ),
            NoServer::Unknown => {
                format!(
                    "Nothing was opened: ticketd can't see which program answers at http://{site}."
                )
            }
        },
    )
}

/// What this browser may change on the site.
fn writes(
    record: Option<&str>,
    throwaway: bool,
    contract: Option<&Contract>,
) -> Result<Writes, Refused> {
    match (record, contract) {
        _ if throwaway => Ok(Writes::Anything),
        (None, None) => Ok(Writes::Nothing),
        (None, Some(_)) => Ok(Writes::ReadOnly),
        (Some(id), contract) => {
            let path = contract.and_then(|contract| contract.record_path(id));
            let path = path.ok_or_else(|| {
                Refused::new(
                    "read_only",
                    "Nothing was opened. This site doesn't tell ticketd how to limit a save to one record, so you can only read it. Leave --record out to read. The person can call the site throwaway in ticketd's Settings.",
                )
            })?;
            Ok(Writes::Record {
                id: id.to_owned(),
                path,
            })
        }
    }
}

/// Chromium's own words where they would not help an agent.
fn why_not_loaded(error: &str) -> Option<&'static str> {
    if error.contains("net::ERR_ABORTED") {
        // All that Chromium says of a redirect to another app, and of an answer without a page.
        Some(
            "The page did not load: Chromium gave up on that address and didn't say why. A redirect to another app ends like this, and so does an answer with no page in it.",
        )
    } else if error.contains("net::ERR_UNSAFE_REDIRECT") {
        Some(
            "The page did not load: it redirects to an address that Chromium lets no website send it to, such as a file.",
        )
    } else {
        None
    }
}

/// What the person reads beside the picture while a step runs.
fn doing(action: &BrowserAction, _look: &Outline) -> String {
    match action {
        BrowserAction::Open { .. } => "Opening the page",
        BrowserAction::Wait { .. } => "Waiting for the page",
        BrowserAction::Screenshot { .. } => "Taking a picture",
        _ => "Reading the page",
    }
    .to_owned()
}

/// A look at the whole page.
struct Look {
    address: String,
    title: String,
    /// Some part of it could not be checked for secrets.
    held_back: bool,
}

impl Room {
    async fn end(mut self) -> bool {
        if let Some((gate, mut driver, _)) = self.driver.take() {
            gate.close();
            driver.end().await;
        }
        self.proxy.cut();
        self.browser.end().await
    }

    async fn perform(
        &mut self,
        job: &Job,
        permit: &Permit,
        action: BrowserAction,
    ) -> Result<Told, Refused> {
        self.same_site(job, &action).await?;
        match action {
            BrowserAction::Open {
                address,
                purpose,
                confirm,
                ..
            } => self.go(job, permit, &address, purpose, confirm).await,
            BrowserAction::Snapshot { part, find } => {
                let look = self.look(job, permit).await?;
                self.show_part(&look, part, find.as_deref())
            }
            BrowserAction::Wait { expect, seconds } => {
                self.wait(job, permit, expect.as_deref(), seconds).await
            }
            BrowserAction::Act { .. } => Err(Refused::new(
                "not_yet",
                "Nothing was done. This version of ticketd only lets an agent read pages.",
            )),
            BrowserAction::Screenshot { part, scale } => {
                self.picture(job, permit, part, scale).await
            }
            // Answered before they get here.
            BrowserAction::Status
            | BrowserAction::Result { .. }
            | BrowserAction::Close
            | BrowserAction::Keep { .. } => {
                Err(Refused::new("invalid_request", "Nothing was done."))
            }
        }
    }

    /// The build that the site named the last time it was asked.
    fn build(&self) -> Option<&str> {
        let named = self.contract.as_ref().filter(|_| self.unread.is_none());
        named.map(|contract| contract.build.as_str())
    }

    /// Another program on the port, a restarted one or another build is a different site.
    async fn same_site(&mut self, job: &Job, action: &BrowserAction) -> Result<(), Refused> {
        let opens = matches!(action, BrowserAction::Open { .. });
        let server = self.server.clone();
        let mut same = blocking(move || server.check()).await? == Still::Same;
        if same && (self.contract.is_some() || (opens && self.unread.is_some())) {
            same = match read_contract(&self.server).await {
                // The first time that the site could say what it is. Only now is known what it lets through.
                Ok(now) if self.contract.is_none() => {
                    let writes = writes(job.record.as_deref(), job.throwaway, now.as_ref())?;
                    (self.contract, self.unread) = (now, None);
                    job.change(|state| {
                        state.view.read_only = matches!(writes, Writes::Nothing);
                        if let Some(ways) = &mut state.ways {
                            ways.writes = writes;
                        }
                        job.hand_over(state);
                    });
                    true
                }
                Ok(now) => {
                    self.unread = None;
                    self.contract == now
                }
                // Its pages can still be read, as in a fresh browser: a site that broke shows why.
                Err(ContractError::Status(status))
                    if opens
                        || (self.unread.is_some()
                            && !matches!(action, BrowserAction::Act { .. })) =>
                {
                    self.unread = Some(status);
                    true
                }
                // The same program, only busy. The page stays, and nothing is done until it is known.
                Err(error @ (ContractError::NoAnswer | ContractError::Status(_))) => {
                    let after = match error {
                        ContractError::Status(_) => {
                            "Try again in a moment, or open the page again to see what the site shows now."
                        }
                        _ => "Try again in a moment.",
                    };
                    return Err(Refused::new(
                        "site_busy",
                        format!(
                            "Nothing was done: ticketd asked which build the site serves. {error}. {after}"
                        ),
                    ));
                }
                Err(_) => false,
            };
            let build = self.build().map(str::to_owned);
            job.change(|state| state.view.build = build);
        }
        if !same {
            job.cut(Ended::SiteChanged);
            return Err(Ended::SiteChanged.told());
        }
        Ok(())
    }

    /// Runs steps of the driver. The gate is open only meanwhile, and only for someone who may still act.
    async fn drive(
        &mut self,
        job: &Job,
        permit: &Permit,
        steps: &[Step],
        limit: Duration,
    ) -> Result<Vec<StepReply>, Refused> {
        let failed = |error: &dyn std::fmt::Display| {
            tracing::warn!(%error, "an agent's browser failed");
            job.cut(Ended::Failed);
            Ended::Failed.told()
        };
        // Every step starts the driver, and the files may have changed since the last one.
        let programs = checked(&self.source)
            .await
            .inspect_err(|_| job.cut(Ended::Failed))?;
        let number = job.state().holding.number();
        job.end_old_driver(self, number).await;
        if self.driver.is_none() {
            // The first step after a hold. What the page asked and tried before it was the person's.
            if self.counted != number {
                self.counted = number;
                self.page.forget_answered();
                self.meanwhile |= self.proxy.report().borrow().refused.len() > self.blocked
                    || !self.page.unmet(self.unmet).is_empty();
                self.forget_blocked();
            }
            let gate = Gate::new(self.browser.line())
                .await
                .map_err(|error| failed(&error))?;
            if self.page.is_empty() {
                gate.starts_empty();
            }
            let page = Arc::clone(&self.page);
            gate.on_load(move |answer| page.comes(answer));
            let gate = Arc::new(gate);
            let driver = AgentBrowser::new(&programs, self.browser.folder(), gate.url())
                .map_err(|error| failed(&error))?;
            let number = {
                let mut state = job.state();
                let number = state.holding.number();
                match &mut state.ways {
                    Some(ways) => ways.gate = Some(Arc::clone(&gate)),
                    None => return Err(job.why().told()),
                }
                number
            };
            self.driver = Some((gate, driver, number));
        }
        let looked = self.looks > 0;
        let Some((gate, driver, number)) = &mut self.driver else {
            return Err(Ended::Failed.told());
        };
        // Under the same lock as everything that takes the access away, so that none of it slips in between.
        let open = permit.run(|| {
            let state = job.state();
            let holder = state.holding.holder();
            if state.ways.is_none() {
                Err(job.why().told())
            } else if holder != Holder::Agent || state.holding.number() != *number {
                Err(held(holder))
            } else {
                Ok(gate.open())
            }
        })??;
        let replies = driver.run(steps, tokio::time::Instant::now() + limit).await;
        drop(open);
        replies.map_err(|error| match error {
            // The step may have reached the page, so what it did is unknown.
            DriverError::TimedOut => {
                job.cut(Ended::Failed);
                Refused::new(
                    "unclear",
                    "The page didn't answer in time, so ticketd closed the browser. Open it again and check what was saved before you go on.",
                )
            }
            DriverError::Refused if looked => {
                job.cut(Ended::Failed);
                windows_refused("ticketd closed the browser, so check what was saved", &error)
            }
            DriverError::Refused => {
                job.cut(Ended::Failed);
                windows_refused("Nothing was opened", &error)
            }
            error => failed(&error),
        })
    }

    async fn go(
        &mut self,
        job: &Job,
        permit: &Permit,
        address: &str,
        purpose: String,
        confirm: bool,
    ) -> Result<Told, Refused> {
        job.change(|state| state.view.purpose = purpose);
        // What a page misses is told anew each time it loads.
        self.forget_blocked();
        self.page.leave();
        self.page_before = self.looks > 0;
        self.page
            .answer_with(if confirm { Answers::Yes } else { Answers::No });
        let downloads = self.page.downloads();
        let open = |address: &str| vec!["open".to_owned(), address.to_owned()];
        let mut steps = vec![open(address)];
        // While a page is open, Chromium loads nothing for an address that differs only after the #, or not at
        // all. What was changed since would not show. From an empty page it always loads.
        if address.contains('#') {
            steps.insert(0, open("about:blank"));
        }
        let replies = self.drive(job, permit, &steps, LOADING).await;
        // A lost answer says nothing about the page. ticketd's own line knows what became of it.
        let lost = matches!(&replies, Ok(replies) if replies.last().is_some_and(|it| it.lost));
        let landed = if lost { self.landed(job).await } else { None };
        self.page.answer_with(Answers::No);
        let replies = replies?;
        let reply = replies.last().ok_or_else(|| Ended::Failed.told())?;
        if let Some(target) = reply.result["targetId"].as_str() {
            self.page.follow(target);
        }
        let error = reply.error.as_deref().unwrap_or("no reason given");
        // The driver's words for a page that isn't done yet. An image that never ends must not hide the rest.
        let slow =
            !reply.success && (error.starts_with("Timed out after ") || (lost && landed.is_none()));
        if !reply.success && !slow && landed != Some(true) {
            // Nothing is wrong with such a page: there is none, and the one before stays.
            if self.page.downloads() > downloads {
                let look = self.look(job, permit).await?;
                let shown = self.look.show(SHORT);
                let said = "That address is a download, not a page, and ticketd downloads nothing. This is what is open now.";
                let mut told = self.tell(said.to_owned(), &look, shown);
                told.code.get_or_insert("download");
                return Ok(told);
            }
            // A page that asked to stay is why, and ticketd knows that.
            let ours = if self.page.stayed() {
                Some("The page before stayed open, so this one did not load.")
            } else {
                why_not_loaded(error)
            };
            let mut told = Told::from(Refused::new(
                "not_loaded",
                ours.unwrap_or("The page did not load. Its error is below."),
            ));
            // Such as the question whether to leave the page before, which is one more way to end up here.
            let mut page = String::new();
            self.add_events(&mut page);
            if ours.is_none() {
                page.push('\n');
                page.push_str(&short(&self.hidden(error), 300));
            }
            let page = page.trim_start();
            told.page = (!page.is_empty()).then(|| page.to_owned());
            return Ok(told);
        }
        // The driver can also wait in vain for a page that is there, when its script tried a download or
        // another app while it loaded.
        let slow = slow && !self.is_there().await;
        // A page that is still loading has had its time.
        if !slow {
            self.page.settle(None, Duration::ZERO).await;
        }
        let look = self.look(job, permit).await?;
        let build = match (self.build(), self.unread) {
            (Some(build), _) => format!("Build {build}"),
            (None, Some(status)) => format!(
                "The build is unknown, because the site answered with status {status} when ticketd asked for it"
            ),
            (None, None) => "The site doesn't name its build".to_owned(),
        };
        let limits = match (&job.record, job.throwaway) {
            _ if self.unread.is_some() => "you can only read",
            (_, true) => "you may change anything",
            (Some(_), _) => "saving is limited to your one record",
            _ => "you can only read",
        };
        let mut said = format!(
            "Open: {build}, {limits}. Chromium {}, fresh and without sign-ins.",
            Programs::BROWSER_VERSION
        );
        if slow {
            said.push_str(&format!(
                "\nThe page is still loading after {} seconds. This is what it shows so far.",
                LOADED_WITHIN.as_secs()
            ));
        }
        let shown = self.look.show(SHORT);
        Ok(self.tell(said, &look, shown))
    }

    /// Waits for the page load that the driver lost track of, and replaces the driver. `None` while the
    /// page is still on its way: ending the driver would stop it.
    async fn landed(&mut self, job: &Job) -> Option<bool> {
        let gate = Arc::clone(&self.driver.as_ref()?.0);
        let until = Instant::now() + LOADED_WITHIN;
        while gate.navigating() && !gate.is_lost() {
            if Instant::now() >= until {
                return None;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        self.replace_driver(job).await;
        if !gate.arrived() {
            return Some(false);
        }
        // Arrived isn't loaded, and the driver that would have waited for that is gone.
        tokio::time::timeout_at(until.into(), self.page.loaded())
            .await
            .ok()?;
        Some(true)
    }

    /// Whether the address that was asked for has arrived and loaded all of it.
    async fn is_there(&self) -> bool {
        let arrived = (self.driver.as_ref()).is_some_and(|it| !it.0.navigating() && it.0.arrived());
        arrived
            && tokio::time::timeout(ASK_LOADED, self.page.loaded())
                .await
                .is_ok()
    }

    /// Ends a driver that lost its way, for a new one. One whose background program died gets none:
    /// the browser ends, as when that happens between two steps.
    async fn replace_driver(&mut self, job: &Job) {
        if let Some((gate, ..)) = &self.driver
            && tokio::time::timeout(DYING, gate.lost()).await.is_ok()
        {
            job.cut(Ended::Failed);
        }
        job.end_driver(self).await;
    }

    async fn wait(
        &mut self,
        job: &Job,
        permit: &Permit,
        expect: Option<&str>,
        seconds: u8,
    ) -> Result<Told, Refused> {
        // The time that was spent waiting for the page counts.
        let until = self.asked + Duration::from_secs(seconds.into());
        // What the agent knows. The looks in between are not told.
        let before = self.known.then(|| self.look.clone());
        let forgotten = self.numbers.forgotten;
        let mut settled = None;
        loop {
            let left = until.saturating_duration_since(Instant::now());
            let still = LOOK_ANYWAY.min(left);
            settled = self.page.settle(settled.as_deref(), still).await;
            let look = match self.look(job, permit).await {
                Err(refused) if refused.code == "loading" && Instant::now() < until => continue,
                look => look?,
            };
            // Nothing of the page was seen, so nothing can be said about what it holds or whether it changed.
            if look.held_back {
                if Instant::now() < until {
                    continue;
                }
                return Ok(held_back(format!("Waited {seconds} seconds.")));
            }
            let found = expect.is_some_and(|words| self.look.says(words));
            let changes = (before.as_ref()).map(|before| self.look.changes_since(before));
            // A new driver numbers everything anew, and that alone is no change of the page.
            let renumbered = self.numbers.forgotten != forgotten;
            let changed = match (&before, &changes) {
                (Some(before), _) if renumbered => !self.look.reads_like(before),
                (_, Some(changes)) => !changes.new.is_empty() || !changes.gone.is_empty(),
                // Nothing to compare with, so the page as it is now is the answer.
                _ => true,
            };
            let over = Instant::now() >= until;
            if found || over || (expect.is_none() && changed) {
                let said = match expect {
                    Some(words) if found => format!("{:?} is on the page.", echoed(words)),
                    Some(words) => {
                        format!(
                            "{:?} did not appear within {seconds} seconds.",
                            echoed(words)
                        )
                    }
                    None if before.is_none() => "This is the page now.".to_owned(),
                    None if changed => "The page changed.".to_owned(),
                    None => format!("Nothing changed within {seconds} seconds."),
                };
                let mut told = match changes {
                    Some(changes) if !renumbered => self.tell_changes(said, &look, &changes),
                    _ => {
                        let said = format!(
                            "{said} Old references don't count any more, so this is the whole page."
                        );
                        let shown = self.look.show(LONG);
                        self.tell(said, &look, shown)
                    }
                };
                if expect.is_some() && !found {
                    told.code = Some("not_there");
                }
                return Ok(told);
            }
        }
    }

    async fn answers(&self) -> Result<(), Refused> {
        if self.page.gives_no_answer().await {
            return Err(Refused::new(
                "loading",
                "The page doesn't answer yet: it is loading its next address, or one of its scripts is busy. `ticketd browser wait --seconds 15` waits for it, and opening another address works too.",
            ));
        }
        Ok(())
    }

    /// A picture of the view or of one control, as a file in the job's folder. Every protected place is
    /// black in it.
    async fn picture(
        &mut self,
        job: &Job,
        permit: &Permit,
        part: Option<Reference>,
        scale: u8,
    ) -> Result<Told, Refused> {
        let no_pictures = || {
            Refused::new(
                "no_pictures",
                "The person didn't allow pictures of this site, and isn't asked again. Tell them that you did not check how the page looks.",
            )
        };
        if !job.may_see() {
            return Err(no_pictures());
        }
        if !matches!(scale, 1 | 2) {
            return Err(Refused::new("invalid_request", "A scale is 1 or 2."));
        }
        self.answers().await?;
        let held_back = || {
            Refused::new(
                "held_back",
                "ticketd held the picture back: it could not tell for sure where the page shows passwords or other secrets, for example because it keeps moving. Try again in a moment. If it stays like this, tell the person that you did not check how the page looks.",
            )
        };
        // A control is named by the latest look, which is too old then.
        if part.is_some() && job.unsure.load(Ordering::Relaxed) {
            return Err(Refused::new(
                "old_reference",
                "The picture of the page was lost meanwhile, so old references don't count any more. Look at the page again.",
            ));
        }
        let mut control = match part {
            None => None,
            Some(part) => Some(self.boxed(job, permit, part).await?),
        };
        self.page.refresh().await;
        let mut steady = None;
        for _ in 0..3 {
            let view = within(self.page.view()).await.ok_or_else(held_back)?;
            let whole = Area {
                left: 0,
                top: 0,
                right: view.size.0,
                bottom: view.size.1,
            };
            let cut = match &control {
                None => whole,
                Some((_, at)) => {
                    if at.within(view.size) != *at {
                        return Err(Refused::new(
                            "held_back",
                            "That control is outside the visible part of the page. Only the visible part can be pictured, and the page can't be scrolled yet. Take the picture of the whole view, or read the control with `ticketd browser snapshot`.",
                        ));
                    }
                    // Eight pixels around it, cut at the edge.
                    Area {
                        left: at.left - 8,
                        top: at.top - 8,
                        right: at.right + 8,
                        bottom: at.bottom + 8,
                    }
                    .within(view.size)
                }
            };
            let longer = cut.width().max(cut.height()) * i64::from(scale);
            #[expect(clippy::cast_precision_loss, reason = "sides of a picture are small")]
            if longer as f64 > LONGEST_SIDE {
                return Err(Refused::new(
                    "too_large",
                    format!(
                        "That picture would be {longer} pixels long, and the most is {LONGEST_SIDE}. Take a smaller part, such as one control with `ticketd browser screenshot e3`, or use scale 1."
                    ),
                ));
            }
            let before = within(self.page.places(&mut self.secrets))
                .await
                .ok_or_else(held_back)?;
            let twice = (scale == 2).then_some((cut, before.view));
            let shot = within(self.page.capture(twice))
                .await
                .ok_or_else(held_back)?;
            let after = within(self.page.places(&mut self.secrets))
                .await
                .ok_or_else(held_back)?;
            // The driver measured the control before the picture. It counts only when it is still there.
            let again = match part {
                None => None,
                Some(part) => Some(self.boxed(job, permit, part).await?),
            };
            if again == control && before == after && before.view == view {
                let of = if scale == 2 { cut } else { whole };
                steady = Some((shot, of, cut, after));
                break;
            }
            control = again;
        }
        let (shot, of, cut, places) = steady.ok_or_else(held_back)?;
        // Of the page in the picture, not of one that comes while it is being written.
        let Seen { address, title, .. } = self.page.seen().borrow().clone();
        let (png, width, height) =
            finish(&shot, of, scale.into(), &places.areas, cut).map_err(|_| held_back())?;
        let number = self.taken + 1;
        let folder = self.browser.folder().join("pictures");
        let file = folder.join(format!("{number}.png"));
        // The person can take the page or the permission while it is being taken. Under the same lock as
        // everything that does that.
        permit.run(|| {
            let mut state = job.state();
            let holder = state.holding.holder();
            if state.ways.is_none() {
                return Err(job.why().told());
            }
            if holder != Holder::Agent {
                return Err(held(holder));
            }
            if !job.may_see() {
                return Err(no_pictures());
            }
            std::fs::create_dir_all(&folder)
                .and_then(|()| std::fs::write(&file, &png))
                .map_err(|error| {
                    tracing::warn!(%error, "could not write an agent's picture");
                    Refused::new("not_saved", "ticketd could not write the picture.")
                })?;
            state
                .taken
                .insert(number, (file.clone(), Sha256::digest(&png).into()));
            if let Some(old) = number.checked_sub(KEPT_PICTURES) {
                state.taken.remove(&old);
            }
            Ok(())
        })??;
        self.taken = number;
        if let Some(old) = number.checked_sub(KEPT_PICTURES) {
            let _ = std::fs::remove_file(folder.join(format!("{old}.png")));
        }
        let what = match &control {
            None => "the visible part of the page".to_owned(),
            Some((name, _)) => name.clone(),
        };
        let blacked = if places.areas.is_empty() {
            ""
        } else {
            " Black places hide passwords and other secrets."
        };
        let page = format!(
            "Picture of {what} at {} {:?}: {width} x {height} pixels at scale {scale}. The page is {} x {}.{blacked}\nFile: {}",
            shown_address(&address, &self.secrets),
            short(&self.hidden(&title), 120),
            places.view.page.0,
            places.view.page.1,
            file.display(),
        );
        Ok(Told {
            code: None,
            said: "Took a picture. Open its file with your image tool (Claude Code: Read, Codex: view_image): a picture that you did not look at is no check.".to_owned(),
            page: Some(page),
        })
    }

    /// Where the driver says a control is, and what to call it.
    async fn boxed(
        &mut self,
        job: &Job,
        permit: &Permit,
        part: Reference,
    ) -> Result<(String, Area), Refused> {
        let gone = || {
            Refused::new(
                "old_reference",
                format!("{part} isn't on the page any more. Look at the whole page again."),
            )
        };
        let control = self.look.control(part).ok_or_else(|| {
            if self.unchecked {
                Refused::new("held_back", format!("Nothing was pictured. {HELD_BACK}"))
            } else {
                gone()
            }
        })?;
        // The driver measures from the frame's own corner.
        if self.look.in_frame(part) {
            return Err(Refused::new(
                "held_back",
                "A control inside a frame can't be pictured by itself. Take the picture of the whole view with `ticketd browser screenshot`.",
            ));
        }
        let name = format!(
            "{} {:?} [{part}]",
            control.role,
            short(&self.hidden(&control.name), 80)
        );
        let step = ["get", "box", &format!("@e{}", control.driver)].map(str::to_owned);
        let replies = self.drive(job, permit, &[step.to_vec()], LOADING).await?;
        let area = replies
            .first()
            .filter(|reply| reply.success)
            .and_then(|reply| {
                let at = |of: &str| reply.result[of].as_f64();
                let (x, y) = (at("x")?, at("y")?);
                Some(Area::around(x, y, x + at("width")?, y + at("height")?, 0.0))
            });
        let Some(area) = area else {
            // As after a failed read: the driver may have lost its way.
            if !self.driver.as_ref().is_some_and(|it| it.0.navigating()) {
                self.replace_driver(job).await;
            }
            return Err(Refused::new(
                "not_read",
                "ticketd could not find out where that control is. Look at the page again.",
            ));
        };
        Ok((name, area))
    }

    /// Reads the whole page, without what nobody may read.
    async fn look(&mut self, job: &Job, permit: &Permit) -> Result<Look, Refused> {
        // The driver would only run into its deadline, and nothing is unclear about reading.
        self.answers().await?;
        // Before and after: a code can be typed, sent and cleared while the driver reads.
        let earlier = self.page.protected().await;
        let step = vec!["snapshot".to_owned()];
        let mut replies = self.drive(job, permit, from_ref(&step), LOADING).await?;
        // Reading changes nothing, so a driver that lost its answer or its way is replaced, once.
        let read_nothing = !replies.first().is_some_and(|reply| reply.success);
        if read_nothing && !self.driver.as_ref().is_some_and(|it| it.0.navigating()) {
            self.replace_driver(job).await;
            replies = self.drive(job, permit, &[step], LOADING).await?;
        }
        let later = self.page.protected().await;
        let reply = replies.first().filter(|reply| reply.success);
        let result = reply.map(|reply| &reply.result);
        let read = result.and_then(|result| {
            let named: HashMap<String, Named> =
                serde_json::from_value(result["refs"].clone()).ok()?;
            Some(Outline::read(
                result["snapshot"].as_str()?,
                &named,
                &mut self.numbers,
            ))
        });
        let Some(mut outline) = read else {
            return Err(Refused::new(
                "not_read",
                "The page could not be read just now. Wait a moment and look again.",
            ));
        };
        let mut held_back = false;
        let mut fields = Vec::new();
        self.secrets.make_room();
        for protected in [earlier, later] {
            match protected {
                Ok(protected) => {
                    fields.extend(protected.fields);
                    self.secrets.extend(protected.secrets);
                }
                Err(error) => {
                    tracing::info!(%error, "a page could not be checked for secrets");
                    held_back = true;
                }
            }
        }
        outline.hide(&fields, &mut self.secrets);
        held_back |= self.secrets.are_too_many();
        self.page.refresh().await;
        job.unsure.store(false, Ordering::Relaxed);
        let Seen { address, title, .. } = self.page.seen().borrow().clone();
        // Its references must not work when nobody could see them.
        self.unchecked = held_back;
        self.known = false;
        self.look = if held_back {
            Outline::default()
        } else {
            outline
        };
        let look = Look {
            address: shown_address(&address, &self.secrets),
            title: self.hidden(&title),
            held_back,
        };
        let secrets = Arc::new(self.secrets.clone());
        job.change(|state| {
            state.secrets = secrets;
            state.looked =
                (!held_back && address.starts_with("http")).then(|| look.address.clone());
            if address.starts_with("http") {
                state.view.address.clone_from(&look.address);
                state.view.title.clone_from(&look.title);
            }
        });
        Ok(look)
    }

    /// The page's words outside its outline, without what nobody may read.
    fn hidden(&self, text: &str) -> String {
        self.secrets.hide(text)
    }

    fn show_part(
        &mut self,
        look: &Look,
        part: Option<Reference>,
        find: Option<&str>,
    ) -> Result<Told, Refused> {
        let mut said = "This is the page now.".to_owned();
        // A page that is held back has no references, which says nothing about the one that was asked for.
        if look.held_back {
            return Ok(held_back(said));
        }
        let mut shown = match part {
            None => self.look.clone(),
            Some(part) => self.look.around(part).ok_or_else(|| {
                Refused::new(
                    "old_reference",
                    format!("{part} isn't on the page any more. Look at the whole page again."),
                )
            })?,
        };
        if let Some(words) = find {
            shown = shown.find(words);
            said = format!("These lines hold {:?}.", echoed(words));
        }
        Ok(self.tell(said, look, shown.show(LONG)))
    }

    /// ticketd's words, and below them what came of the page: what it asked and tried, then its lines. A line
    /// of the page always starts with a role, so no page can write a line that looks like ticketd's.
    fn tell(&mut self, said: String, look: &Look, shown: crate::outline::Shown) -> Told {
        if look.held_back {
            return held_back(said);
        }
        self.looks += 1;
        self.known = true;
        let mut events = String::new();
        self.add_events(&mut events);
        let mut page = events.trim_start().to_owned();
        if !page.is_empty() {
            page.push('\n');
        }
        page.push_str(&format!(
            "Look {} at {} {:?}:",
            self.looks,
            look.address,
            short(&look.title, 120)
        ));
        if shown.text.is_empty() {
            page.push_str("\n(nothing)");
        } else {
            page.push('\n');
            page.push_str(&shown.text);
        }
        if shown.left_out > 0 {
            page.push_str(&format!(
                "\n({} lines left out. Ask for one part with `ticketd browser snapshot e12`, or for some words with `--find \"Save\"`.)",
                shown.left_out
            ));
        }
        Told {
            code: None,
            said,
            page: Some(page),
        }
    }

    fn tell_changes(&mut self, said: String, look: &Look, changes: &Changes) -> Told {
        let mut lines = Vec::new();
        let mut left_out = 0;
        let mut size = 0;
        let signed = |sign: char| move |line: &String| format!("{sign} {line}");
        for line in
            (changes.new.iter().map(signed('+'))).chain(changes.gone.iter().map(signed('-')))
        {
            size += line.len() + 1;
            if size <= SHORT {
                lines.push(line);
            } else {
                left_out += 1;
            }
        }
        let text = if lines.is_empty() {
            "(nothing changed since your last look)".to_owned()
        } else {
            lines.join("\n")
        };
        self.tell(said, look, crate::outline::Shown { text, left_out })
    }

    fn forget_blocked(&mut self) {
        self.proxy.forget_refused();
        self.page.forget_unmet();
        (self.blocked, self.unmet) = (0, 0);
    }

    /// What the page asked and what ticketd kept from it since the last answer.
    fn add_events(&mut self, said: &mut String) {
        let (answered, mut unlisted) = self.page.answered();
        for (question, yes) in answered {
            // A page that talks without end must not push its own look out of the answer. The words of one that
            // nobody could check stay with it.
            let own_words = question.kind != "beforeunload" || yes;
            if said.len() > DIALOG_WORDS || (own_words && !self.known) {
                unlisted += 1;
                continue;
            }
            let words = short(&self.hidden(&question.words), 200);
            said.push_str(&match (question.kind.as_str(), yes) {
                ("alert", _) => format!("\nThe page showed a message: {words:?}."),
                ("beforeunload", false) => {
                    "\nThe page asked whether to leave it, and ticketd answered no. Repeat with --confirm to leave."
                        .to_owned()
                }
                (_, false) => format!(
                    "\nThe page asked {words:?}, and ticketd answered no. Repeat with --confirm to answer yes."
                ),
                (_, true) => format!("\nThe page asked {words:?}, and ticketd answered yes."),
            });
        }
        if unlisted > 0 {
            said.push_str(&format!(
                "\nThe page asked or showed {unlisted} more dialogs, which ticketd doesn't list."
            ));
        }
        if std::mem::take(&mut self.meanwhile) {
            said.push_str("\nWhile the page wasn't yours, ticketd held back something that it asked for. If anything is missing, open the page again: the answer then says what.");
        }
        let blocked: Vec<(Blocked, String)> = {
            let report = self.proxy.report();
            let report = report.borrow();
            let new = report.refused.iter().skip(self.blocked);
            new.cloned().collect()
        };
        self.blocked += blocked.len();
        let refused = blocked
            .iter()
            .any(|(kind, _)| *kind != Blocked::OnlyListens);
        for kind in [
            Blocked::OtherAddress,
            Blocked::Encrypted,
            Blocked::Change,
            Blocked::OnlyListens,
            Blocked::NoSocket,
            Blocked::ServiceWorker,
        ] {
            let what: Vec<String> = (blocked.iter())
                .filter(|(it, _)| *it == kind)
                .map(|(_, what)| format!("{:?}", short(&self.hidden(what), 80)))
                .collect();
            if what.is_empty() {
                continue;
            }
            let what = what.join(", ");
            said.push('\n');
            said.push_str(&match kind {
                Blocked::OtherAddress => format!("ticketd blocked requests to other addresses: {what}. The page may look different. Data from another port comes only through the site's own server."),
                Blocked::Encrypted => format!("ticketd passes nothing encrypted on, also not to the site: {what}."),
                Blocked::Change => format!("ticketd held back what the page wanted to change or send: {what}. Data that the page asks for in this way is missing."),
                Blocked::OnlyListens => "The page has a live connection (WebSocket) that only listens: ticketd holds back what the page sends over it. After a change to the code, open the page again.".to_owned(),
                Blocked::NoSocket => format!("The site refused a live connection (WebSocket) of the page: {what}. What comes over it is missing. If the development server itself uses it, the page's scripts may not run: open the address that the server prints when it starts."),
                Blocked::ServiceWorker => format!("ticketd runs no service workers, and blocked the one of {what}."),
            });
        }
        let unmet = self.page.unmet(self.unmet);
        self.unmet += unmet.len();
        let page_before = std::mem::take(&mut self.page_before);
        for (kind, told) in [
            (Unmet::Download, "ticketd downloads nothing"),
            (Unmet::Window, "ticketd opens no second window"),
            (Unmet::App, "ticketd opens no other app"),
        ] {
            let what: Vec<String> = (unmet.iter())
                .filter(|(it, _)| *it == kind)
                .map(|(_, what)| format!("{:?}", short(&self.hidden(what), 200)))
                .collect();
            if !what.is_empty() {
                said.push_str(&format!("\n{told}: {}.", what.join(", ")));
            }
        }
        if page_before && (refused || !unmet.is_empty()) {
            said.push_str("\nSome of this may come from the page before, which was still open when you asked for this one.");
        }
    }
}

const HELD_BACK: &str = "ticketd could not check every part of this page for passwords, so it shows nothing of it. Look again in a moment. If it stays like this, tell the person.";

/// The answer when a part of the page could not be checked for passwords: nothing of the page.
fn held_back(mut said: String) -> Told {
    said.push('\n');
    said.push_str(HELD_BACK);
    Told {
        code: Some("held_back"),
        said,
        page: None,
    }
}

/// A page's address as it is told, also in ticketd's own sentences: without what nobody may read. A page can
/// make it as long as it likes.
fn shown_address(address: &str, secrets: &Secrets) -> String {
    short(&secrets.hide(address), 500)
}

/// The agent's own words, said back. A long one must not push the look out of the answer.
fn echoed(words: &str) -> String {
    short(words, 200)
}

/// One line of at most `limit` bytes.
fn short(text: &str, limit: usize) -> String {
    let mut text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.len() > limit {
        text.truncate(text.floor_char_boundary(limit));
        text.push('…');
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_that_could_not_be_checked_for_passwords_is_held_back_and_says_so() {
        let answer = held_back("This is the page now.".to_owned());
        assert_eq!((answer.code, answer.page), (Some("held_back"), None));
        assert!(
            answer
                .said
                .contains("for passwords, so it shows nothing of it")
        );
    }
}
