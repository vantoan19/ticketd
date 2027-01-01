//! ticketd's own look at the page, beside the driver's: where it is, its picture, the questions it asks,
//! and what on it nobody may read.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use base64::{Engine, engine::general_purpose::STANDARD};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::watch;

use crate::{
    browser::SIZE,
    line::{Line, LineError},
    secrets::names_a_secret,
};

/// Dialogs that an answer tells one by one, and refusals of each kind that are told at all.
const LISTED: usize = 20;

/// A page counts as settled when nothing on it changed for this long, or after the longer time.
const QUIET: Duration = Duration::from_millis(200);
const LONGEST: Duration = Duration::from_millis(1500);

/// Returns when nothing changed for `quiet`, or after `longest`. With `since`, an earlier answer, it waits
/// for a change first, for `still` at most. The answer names the document and counts its changes.
const SETTLE: &str = "(since, still, quiet, longest) => new Promise((done) => {
    const all = {subtree: true, childList: true, attributes: true, characterData: true};
    if (globalThis.ticketdChanges === undefined) {
        globalThis.ticketdChanges = 0;
        new MutationObserver(() => ticketdChanges++).observe(document, all);
    }
    const now = () => `${performance.timeOrigin} ${ticketdChanges}`;
    let next, latest;
    const end = () => { watcher.disconnect(); clearTimeout(next); clearTimeout(latest); done(now()); };
    const rest = (time) => { clearTimeout(next); next = setTimeout(end, time); };
    const moves = () => { latest ??= setTimeout(end, longest); rest(quiet); };
    const watcher = new MutationObserver(moves);
    watcher.observe(document, all);
    if (now() === since) rest(still); else moves();
})";

/// What a hung page may cost beyond that.
const HUNG: Duration = Duration::from_secs(4);

/// Chromium's words for an answer to a dialog when the next page has begun to arrive. Nothing can close the
/// dialog then, and the next page waits for it: this tab hangs for good.
const TOO_LATE: &str = "Not attached to an active page";

/// Shorter secrets are hidden only in their own field: taking every "7" out of a page helps nobody.
pub(crate) const SHORTEST_SECRET: usize = 4;

/// One picture of the page, as Chromium sent it.
#[derive(Debug)]
pub struct Picture {
    /// Goes up with every picture.
    pub number: u64,
    /// A JPEG in base64.
    pub jpeg: String,
}

/// "Are you sure?", "Leave this page?" and the like.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Question {
    pub kind: String,
    pub words: String,
}

/// One thing that a person does on the page. Places are parts of the picture: 0 is its left or upper edge,
/// 1 the opposite one. `modifiers` adds up 1 for Alt, 2 for Ctrl, 4 for Meta and 8 for Shift.
#[cfg_attr(
    feature = "desktop-bindings",
    derive(ts_rs::TS),
    ts(rename = "AgentBrowserInput")
)]
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Input {
    Mouse {
        action: MouseAction,
        x: f64,
        y: f64,
        button: MouseButton,
        /// The buttons that are down, as the browser of the pane counts them.
        buttons: u8,
        clicks: u8,
        modifiers: u8,
    },
    Wheel {
        x: f64,
        y: f64,
        across: f64,
        down: f64,
        modifiers: u8,
    },
    Key {
        down: bool,
        key: String,
        code: String,
        /// What the key writes, if anything.
        text: Option<String>,
        /// The number of the key on Windows.
        number: u16,
        repeats: bool,
        modifiers: u8,
    },
    /// From an input method, or pasted.
    Text { text: String },
}

#[cfg_attr(
    feature = "desktop-bindings",
    derive(ts_rs::TS),
    ts(rename = "AgentBrowserMouseAction")
)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MouseAction {
    Down,
    Up,
    Move,
}

#[cfg_attr(
    feature = "desktop-bindings",
    derive(ts_rs::TS),
    ts(rename = "AgentBrowserMouseButton")
)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MouseButton {
    None,
    Left,
    Middle,
    Right,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Seen {
    pub address: String,
    pub title: String,
    /// The page waits for an answer to this.
    pub question: Option<Question>,
    /// Chromium shows a dialog. An answer that is still on its way closes nothing yet.
    pub dialog: bool,
    /// It is beyond help, or it hangs for good.
    pub crashed: bool,
}

/// What Chromium refuses a page without telling it to anybody else.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Unmet {
    Download,
    Window,
    App,
}

/// Who answers when the page asks something.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Answers {
    #[default]
    No,
    Yes,
    /// A person looks at the page.
    Person,
}

#[derive(Debug)]
pub(crate) struct Protected {
    /// Values to hide wherever they stand.
    pub secrets: Vec<String>,
    /// Role and name of the fields that hold something secret.
    pub fields: Vec<(String, String)>,
}

pub(crate) struct Page {
    shared: Arc<Shared>,
    listener: u64,
}

struct Shared {
    line: Line,
    state: Mutex<State>,
    seen: watch::Sender<Seen>,
    pictures: watch::Sender<Option<Arc<Picture>>>,
}

/// Where the page is that was asked for. See [`Page::leave`].
#[derive(Default, PartialEq)]
enum Next {
    /// It is the one that is open.
    #[default]
    Open,
    /// Chromium hasn't said yet what becomes of it.
    Asked,
    /// It comes with this loader.
    Coming(String),
}

#[derive(Default)]
struct State {
    /// ticketd's session for each open page, by its target.
    pages: HashMap<String, String>,
    /// Frames that Chromium runs apart, each with the session of its page.
    frames: HashMap<String, String>,
    current: Option<String>,
    answers: Answers,
    answered: Vec<(Question, bool)>,
    /// Answered beyond [`LISTED`]. A page can ask without end.
    unlisted: usize,
    next: Next,
    /// Each once, in the order they came.
    unmet: Vec<(Unmet, String)>,
    /// Counts every download, so that an address that is one can be told apart.
    downloads: u64,
    watched: bool,
    number: u64,
}

impl Page {
    /// Watches every page of this browser. Call it before the first one is opened, or a page that asks
    /// something right away hangs.
    pub(crate) async fn watch(
        line: &Line,
        pictures: watch::Sender<Option<Arc<Picture>>>,
    ) -> Result<Self, LineError> {
        let shared = Arc::new(Shared {
            line: line.clone(),
            state: Mutex::default(),
            seen: watch::Sender::default(),
            pictures,
        });
        let events = Arc::clone(&shared);
        let page = Self {
            listener: line.listen(move |event| events.event(event)),
            shared,
        };
        let only_pages = json!([{"type": "page"}]);
        line.call(
            None,
            "Target.setDiscoverTargets",
            json!({"discover": true, "filter": only_pages}),
        )
        .await?;
        line.call(
            None,
            "Target.setAutoAttach",
            json!({"autoAttach": true, "waitForDebuggerOnStart": false, "flatten": true, "filter": only_pages}),
        )
        .await?;
        Ok(page)
    }

    pub(crate) fn seen(&self) -> watch::Receiver<Seen> {
        self.shared.seen.subscribe()
    }

    pub(crate) fn is_empty(&self) -> bool {
        !self.shared.seen.borrow().address.starts_with("http")
    }

    /// The driver names the page it works on.
    pub(crate) fn follow(&self, target: &str) {
        let mut state = self.shared.state();
        if state.current.as_deref() != Some(target) {
            let watched = state.watched;
            self.shared.cast(&mut state, false);
            self.shared.no_dialog();
            state.current = Some(target.to_owned());
            if watched {
                self.shared.cast(&mut state, true);
            }
        }
    }

    /// Pictures are taken only while somebody watches. The newest one replaces the last.
    pub(crate) fn take_pictures(&self, take: bool) {
        let mut state = self.shared.state();
        if state.watched != take {
            self.shared.cast(&mut state, take);
        }
    }

    /// Who answers from now on. A question that waits for a person is answered by the change.
    pub(crate) fn answer_with(&self, answers: Answers) {
        let mut state = self.shared.state();
        state.answers = answers;
        if answers != Answers::Person && self.shared.seen.borrow().question.is_some() {
            self.shared.answer(&mut state, answers == Answers::Yes);
        }
    }

    pub(crate) fn answer(&self, yes: bool) {
        let mut state = self.shared.state();
        if self.shared.seen.borrow().question.is_some() {
            self.shared.answer(&mut state, yes);
        }
    }

    /// Another page is asked for. What this one said and still says goes with it, or it would be told as the
    /// next one's. It counts again if the next one doesn't come by the time that somebody asks.
    pub(crate) fn leave(&self) {
        self.forget_answered();
        self.shared.state().next = Next::Asked;
    }

    /// Chromium's answer to the load of the next page. One that names neither a loader nor an error stays in
    /// this page and only goes to another place in it, as after a change behind the `#`.
    pub(crate) fn comes(&self, answer: &Value) {
        let result = &answer["result"];
        let next = match result["loaderId"].as_str() {
            Some(loader) => Next::Coming(loader.to_owned()),
            None if answer["error"].is_null() && result["errorText"].is_null() => Next::Open,
            None => return,
        };
        self.shared.state().next = next;
    }

    /// What was answered up to now isn't told.
    pub(crate) fn forget_answered(&self) {
        let mut state = self.shared.state();
        state.answered.clear();
        state.unlisted = 0;
    }

    /// The first questions that were answered since the last call and how, and how many came after them.
    pub(crate) fn answered(&self) -> (Vec<(Question, bool)>, usize) {
        let mut state = self.shared.state();
        state.next = Next::Open;
        let answered = std::mem::take(&mut state.answered);
        (answered, std::mem::take(&mut state.unlisted))
    }

    /// Whether an answer that is still to be told kept a page from being left.
    pub(crate) fn stayed(&self) -> bool {
        let state = self.shared.state();
        (state.answered.iter()).any(|(question, yes)| question.kind == "beforeunload" && !yes)
    }

    /// What was refused after the first `heard` entries.
    pub(crate) fn unmet(&self, heard: usize) -> Vec<(Unmet, String)> {
        let state = self.shared.state();
        state.unmet.iter().skip(heard).cloned().collect()
    }

    pub(crate) fn forget_unmet(&self) {
        self.shared.state().unmet.clear();
    }

    pub(crate) fn downloads(&self) -> u64 {
        self.shared.state().downloads
    }

    /// A page that loads its next address, or whose script is busy, holds every question back.
    pub(crate) async fn gives_no_answer(&self) -> bool {
        let Ok(session) = self.session() else {
            return false;
        };
        let asked = self.call(&session, "Page.getFrameTree", json!({}));
        tokio::time::timeout(HUNG, asked).await.is_err()
    }

    pub(crate) fn session(&self) -> Result<String, LineError> {
        let state = self.shared.state();
        state.session().map(str::to_owned).ok_or(LineError::Gone)
    }

    pub(crate) async fn call(
        &self,
        session: &str,
        method: &str,
        params: Value,
    ) -> Result<Value, LineError> {
        self.shared.line.call(Some(session), method, params).await
    }

    /// Passes on what a person does, without waiting and in the order of the calls. A place outside the page
    /// goes nowhere.
    pub(crate) fn input(&self, input: &Input) -> Result<(), LineError> {
        let state = self.shared.state();
        let session = state.session().ok_or(LineError::Gone)?;
        let Some((method, params)) = input.command() else {
            return Ok(());
        };
        self.shared.line.send(Some(session), method, params, |_| {})
    }

    /// Asks for the page's address and title. Chromium doesn't tell every change of a title by itself.
    pub(crate) async fn refresh(&self) {
        let target = self.shared.state().current.clone();
        let asked =
            self.shared
                .line
                .call(None, "Target.getTargetInfo", json!({"targetId": target}));
        if let Ok(Ok(answer)) = tokio::time::timeout(HUNG, asked).await {
            self.shared.name(&answer["targetInfo"]);
        }
    }

    /// Returns when the page has been quiet for a moment. A page that never rests is not waited for.
    /// With the answer of an earlier call, a page that didn't change since is given up to `still` for it.
    pub(crate) async fn settle(&self, since: Option<&str>, still: Duration) -> Option<String> {
        let quiet = async {
            let session = self.session()?;
            let tree = self.call(&session, "Page.getFrameTree", json!({})).await?;
            let world = self
                .call(
                    &session,
                    "Page.createIsolatedWorld",
                    json!({"frameId": tree["frameTree"]["frame"]["id"], "worldName": "ticketd"}),
                )
                .await?;
            let script = format!(
                "({SETTLE})({}, {}, {}, {})",
                json!(since),
                still.as_millis(),
                QUIET.as_millis(),
                LONGEST.as_millis(),
            );
            self.call(
                &session,
                "Runtime.evaluate",
                json!({
                    "contextId": world["executionContextId"],
                    "expression": script,
                    "awaitPromise": true,
                    "returnByValue": true,
                }),
            )
            .await
        };
        // A page that was replaced meanwhile ends the wait too, and the look that follows shows it.
        let settled = tokio::time::timeout(still + LONGEST + HUNG, quiet).await;
        Some(settled.ok()?.ok()?["result"]["value"].as_str()?.to_owned())
    }

    /// Returns when the document and everything it brings along has loaded.
    pub(crate) async fn loaded(&self) {
        let asked =
            json!({"expression": "document.readyState === 'complete'", "returnByValue": true});
        loop {
            if let Ok(session) = self.session()
                && let Ok(answer) = self.call(&session, "Runtime.evaluate", asked.clone()).await
                && answer["result"]["value"] == true
            {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    /// The page's session, and after it those of its frames that run apart.
    pub(crate) fn sessions(&self) -> Result<Vec<String>, LineError> {
        let state = self.shared.state();
        let page = state.session().ok_or(LineError::Gone)?;
        let mut sessions = vec![page.to_owned()];
        sessions.extend(
            state
                .frames
                .iter()
                .filter(|(_, of)| of.as_str() == page)
                .map(|(frame, _)| frame.clone()),
        );
        Ok(sessions)
    }

    /// Every secret on the page now. An error means that some part could not be looked at.
    pub(crate) async fn protected(&self) -> Result<Protected, LineError> {
        let sessions = self.sessions()?;
        let mut protected = Protected {
            secrets: Vec::new(),
            fields: Vec::new(),
        };
        let look = async {
            for session in sessions {
                let snapshot = self
                    .call(
                        &session,
                        "DOMSnapshot.captureSnapshot",
                        json!({"computedStyles": []}),
                    )
                    .await?;
                for (node, value) in secret_fields(&snapshot) {
                    let field = self
                        .call(
                            &session,
                            "Accessibility.getPartialAXTree",
                            json!({"backendNodeId": node, "fetchRelatives": false}),
                        )
                        .await?;
                    let word = |of: &str| {
                        let word = field["nodes"][0][of]["value"].as_str();
                        word.unwrap_or_default().trim().to_owned()
                    };
                    protected.fields.push((word("role"), word("name")));
                    if value.chars().count() >= SHORTEST_SECRET {
                        protected.secrets.push(value);
                    }
                }
            }
            Ok(())
        };
        tokio::time::timeout(HUNG, look)
            .await
            .unwrap_or_else(|_| Err(LineError::Refused("no answer in time".to_owned())))
            .map(|()| protected)
    }
}

impl Drop for Page {
    fn drop(&mut self) {
        self.shared.line.forget(self.listener);
        self.shared.pictures.send_replace(None);
    }
}

impl State {
    fn session(&self) -> Option<&str> {
        self.pages.get(self.current.as_deref()?).map(String::as_str)
    }

    /// Whether this is a page or a frame that ticketd attached itself, and not the driver.
    fn ours(&self, session: &str) -> bool {
        self.frames.contains_key(session) || self.pages.values().any(|it| it == session)
    }

    /// What happens while a person holds the page is theirs, and isn't even kept.
    fn refused(&mut self, kind: Unmet, what: &str) {
        let mut of_this_kind = self.unmet.iter().filter(|(it, _)| *it == kind);
        if self.answers != Answers::Person
            && !what.is_empty()
            && of_this_kind.clone().count() < LISTED
            && of_this_kind.all(|(_, known)| known != what)
        {
            self.unmet.push((kind, what.to_owned()));
        }
    }
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Fails only when the browser is gone, and its end is noticed elsewhere.
    fn tell(&self, session: &str, method: &str, params: Value) {
        let _ = self.line.send(Some(session), method, params, |_| {});
    }

    fn cast(&self, state: &mut State, on: bool) {
        state.watched = on;
        if !on {
            self.pictures.send_replace(None);
        }
        let Some(session) = state.session() else {
            return;
        };
        if on {
            let size = json!({"format": "jpeg", "quality": 80});
            self.tell(session, "Page.startScreencast", size);
        } else {
            self.tell(session, "Page.stopScreencast", json!({}));
        }
    }

    /// Keeps the address and title of the page.
    fn name(&self, info: &Value) {
        let text = |of: &str| info[of].as_str().unwrap_or_default();
        self.seen.send_if_modified(|seen| {
            let changed = seen.address != text("url") || seen.title != text("title");
            text("url").clone_into(&mut seen.address);
            text("title").clone_into(&mut seen.title);
            changed
        });
    }

    fn answer(&self, state: &mut State, yes: bool) {
        let Some(session) = state.session() else {
            return;
        };
        let seen = self.seen.clone();
        let answer = json!({"accept": yes});
        // Fails only when the browser is gone, and its end is noticed elsewhere.
        let _ = self.line.send(
            Some(session),
            "Page.handleJavaScriptDialog",
            answer,
            move |it| {
                if it.is_some_and(|it| it["error"]["message"] == TOO_LATE) {
                    seen.send_modify(|seen| seen.crashed = true);
                }
            },
        );
        self.seen.send_modify(|seen| {
            if let Some(question) = seen.question.take() {
                if state.answered.len() < LISTED {
                    state.answered.push((question, yes));
                } else {
                    state.unlisted += 1;
                }
            }
        });
    }

    fn no_dialog(&self) {
        self.seen.send_if_modified(|seen| {
            let had = seen.dialog;
            seen.question = None;
            seen.dialog = false;
            had
        });
    }

    fn event(&self, event: &Value) {
        let params = &event["params"];
        let method = event["method"].as_str().unwrap_or_default();
        let session = event["sessionId"].as_str();
        let mut state = self.state();
        match (method, session) {
            ("Target.attachedToTarget", _) => {
                let Some(new) = params["sessionId"].as_str() else {
                    return;
                };
                match session {
                    None => {
                        let target = params["targetInfo"]["targetId"].as_str();
                        let target = target.unwrap_or_default().to_owned();
                        state.pages.insert(target.clone(), new.to_owned());
                        // Until the driver says which one it uses.
                        state.current.get_or_insert(target);
                        if state.watched {
                            self.cast(&mut state, true);
                        }
                    }
                    Some(parent) => {
                        // A frame inside a frame belongs to the same page.
                        let page = state.frames.get(parent).map_or(parent, String::as_str);
                        if !state.pages.values().any(|it| it == page) {
                            return;
                        }
                        let page = page.to_owned();
                        state.frames.insert(new.to_owned(), page);
                    }
                }
                self.tell(new, "Page.enable", json!({}));
                self.tell(
                    new,
                    "Target.setAutoAttach",
                    json!({"autoAttach": true, "waitForDebuggerOnStart": false, "flatten": true, "filter": [{"type": "iframe"}]}),
                );
            }
            ("Target.detachedFromTarget", _) => {
                let gone = params["sessionId"].as_str().unwrap_or_default();
                state.pages.retain(|_, page| page != gone);
                state.frames.retain(|frame, of| frame != gone && of != gone);
            }
            ("Target.targetInfoChanged" | "Target.targetCrashed", None) => {
                let info = &params["targetInfo"];
                let crashed = method == "Target.targetCrashed";
                let target = if crashed { params } else { info };
                if state.current.as_deref() != target["targetId"].as_str() {
                    return;
                }
                if crashed {
                    self.seen.send_modify(|seen| seen.crashed = true);
                } else {
                    self.name(info);
                }
            }
            ("Browser.downloadWillBegin", None) => {
                state.downloads += 1;
                let name = params["suggestedFilename"].as_str().unwrap_or_default();
                state.refused(Unmet::Download, name);
            }
            ("Page.windowOpen" | "Page.frameRequestedNavigation", Some(session))
                if state.ours(session) =>
            {
                let address = params["url"].as_str().unwrap_or_default();
                if let Some(scheme) = other_app(address) {
                    // Only the scheme: the rest can hold private words.
                    state.refused(Unmet::App, &format!("{scheme}:"));
                } else if method == "Page.windowOpen" {
                    state.refused(Unmet::Window, address);
                }
            }
            (_, Some(session)) if state.session() == Some(session) => match method {
                "Page.screencastFrame" => {
                    self.tell(
                        session,
                        "Page.screencastFrameAck",
                        json!({"sessionId": params["sessionId"]}),
                    );
                    // For a moment around a clipped picture, Chromium draws the page at that size, and its
                    // metadata doesn't tell.
                    if state.watched
                        && let Some(jpeg) = params["data"].as_str()
                        && size(jpeg).is_none_or(|size| size == SIZE)
                    {
                        state.number += 1;
                        self.pictures.send_replace(Some(Arc::new(Picture {
                            number: state.number,
                            jpeg: jpeg.to_owned(),
                        })));
                    }
                }
                "Page.javascriptDialogOpening" => {
                    let text = |of: &str| params[of].as_str().unwrap_or_default().to_owned();
                    let question = Question {
                        kind: text("type"),
                        words: text("message"),
                    };
                    // An alert only wants to be read.
                    let only_tells = question.kind == "alert";
                    // A yes is for leaving this page and for the next one, not for what else this one asks.
                    let meant = state.next == Next::Open || question.kind == "beforeunload";
                    self.seen.send_modify(|seen| {
                        seen.question = Some(question);
                        seen.dialog = true;
                    });
                    match state.answers {
                        Answers::Person => {}
                        answers => {
                            let yes = only_tells || (meant && answers == Answers::Yes);
                            self.answer(&mut state, yes);
                        }
                    }
                }
                // Whoever answered it. Chromium does so itself when the driver of an open question ends.
                "Page.javascriptDialogClosed" => self.no_dialog(),
                "Page.frameNavigated" => {
                    let loader = params["frame"]["loaderId"].as_str().unwrap_or_default();
                    // The page before can load itself anew meanwhile, and that is still the page before.
                    if state.next == Next::Coming(loader.to_owned()) {
                        state.next = Next::Open;
                        // The step that left the page was asked whether to, so that is told.
                        (state.answered).retain(|(question, _)| question.kind == "beforeunload");
                        state.unlisted = 0;
                    }
                }
                _ => {}
            },
            _ => {}
        }
    }
}

impl Input {
    /// Chromium's command for it. A press outside the page is none. Letting go there counts at the edge, or
    /// the button would stay down.
    fn command(&self) -> Option<(&'static str, Value)> {
        let (width, height) = (f64::from(SIZE.0), f64::from(SIZE.1));
        let place = |x: f64, y: f64, any: bool| {
            let inside = (0.0..=1.0).contains(&x) && (0.0..=1.0).contains(&y);
            (any || inside).then(|| (x.clamp(0.0, 1.0) * width, y.clamp(0.0, 1.0) * height))
        };
        Some(match self {
            Self::Mouse {
                action,
                x,
                y,
                button,
                buttons,
                clicks,
                modifiers,
            } => {
                let (x, y) = place(*x, *y, *action != MouseAction::Down)?;
                let kind = match action {
                    MouseAction::Down => "mousePressed",
                    MouseAction::Up => "mouseReleased",
                    MouseAction::Move => "mouseMoved",
                };
                let button = match button {
                    MouseButton::None => "none",
                    MouseButton::Left => "left",
                    MouseButton::Middle => "middle",
                    MouseButton::Right => "right",
                };
                (
                    "Input.dispatchMouseEvent",
                    json!({
                        "type": kind, "x": x, "y": y, "button": button, "buttons": buttons,
                        "clickCount": clicks, "modifiers": modifiers,
                    }),
                )
            }
            Self::Wheel {
                x,
                y,
                across,
                down,
                modifiers,
            } => {
                let (x, y) = place(*x, *y, false)?;
                (
                    "Input.dispatchMouseEvent",
                    json!({
                        "type": "mouseWheel", "x": x, "y": y, "deltaX": across, "deltaY": down,
                        "modifiers": modifiers,
                    }),
                )
            }
            Self::Key {
                down,
                key,
                code,
                text,
                number,
                repeats,
                modifiers,
            } => {
                let kind = match (down, text) {
                    (true, Some(_)) => "keyDown",
                    (true, None) => "rawKeyDown",
                    (false, _) => "keyUp",
                };
                let mut params = json!({
                    "type": kind, "key": key, "code": code, "windowsVirtualKeyCode": number,
                    "autoRepeat": repeats, "modifiers": modifiers,
                });
                if let (true, Some(text)) = (down, text) {
                    params["text"] = text.as_str().into();
                }
                ("Input.dispatchKeyEvent", params)
            }
            Self::Text { text } => ("Input.insertText", json!({"text": text})),
        })
    }
}

/// The scheme of an address that Chromium would hand to another program.
fn other_app(address: &str) -> Option<String> {
    let scheme = url::Url::parse(address).ok()?.scheme().to_owned();
    let browsers = [
        "about",
        "blob",
        "chrome",
        "chrome-error",
        "data",
        "devtools",
        "file",
        "filesystem",
        "http",
        "https",
        "javascript",
        "view-source",
        "ws",
        "wss",
    ];
    (!browsers.contains(&scheme.as_str())).then_some(scheme)
}

/// Width and height of a JPEG in base64, from its header.
fn size(jpeg: &str) -> Option<(u16, u16)> {
    let start = STANDARD.decode(jpeg.get(..4096).unwrap_or(jpeg)).ok()?;
    let mut rest = start.get(2..)?;
    loop {
        let [0xFF, kind, a, b, segment @ ..] = rest else {
            return None;
        };
        if matches!(kind, 0xC0..=0xC2) {
            let [_, height, h, width, w, ..] = segment else {
                return None;
            };
            let number = |high, low| u16::from_be_bytes([high, low]);
            return Some((number(*width, *w), number(*height, *h)));
        }
        rest = rest.get(2 + usize::from(u16::from_be_bytes([*a, *b]))..)?;
    }
}

/// Node and value of each field that holds something secret, in every document of the snapshot.
pub(crate) fn secret_fields(snapshot: &Value) -> Vec<(i64, String)> {
    let word = |index: &Value| -> &str {
        index
            .as_u64()
            .and_then(|index| snapshot["strings"][usize::try_from(index).ok()?].as_str())
            .unwrap_or_default()
    };
    let mut fields = Vec::new();
    for document in snapshot["documents"].as_array().into_iter().flatten() {
        let nodes = &document["nodes"];
        for values in [&nodes["inputValue"], &nodes["textValue"]] {
            let indexes = values["index"].as_array().into_iter().flatten();
            for (index, value) in indexes.zip(values["value"].as_array().into_iter().flatten()) {
                let value = word(value);
                let Some(index) = index.as_u64().and_then(|index| usize::try_from(index).ok())
                else {
                    continue;
                };
                let attributes = nodes["attributes"][index].as_array();
                let pairs: Vec<(&str, &str)> = attributes
                    .map(Vec::as_slice)
                    .unwrap_or_default()
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|[name, value]| (word(name), word(value)))
                    .collect();
                if !value.is_empty()
                    && is_secret(&pairs)
                    && let Some(node) = nodes["backendNodeId"][index].as_i64()
                {
                    fields.push((node, value.to_owned()));
                }
            }
        }
    }
    fields
}

fn is_secret(attributes: &[(&str, &str)]) -> bool {
    let of = |wanted: &str| {
        attributes
            .iter()
            .find(|(name, _)| *name == wanted)
            .map_or("", |(_, value)| *value)
    };
    // Their values are words on the page, not something a person typed.
    let holds_text = !["button", "checkbox", "image", "radio", "reset", "submit"]
        .iter()
        .any(|kind| of("type").eq_ignore_ascii_case(kind));
    let card = |word: &str| {
        matches!(
            word,
            "cc-number" | "cc-exp" | "cc-exp-month" | "cc-exp-year"
        )
    };
    holds_text
        && (of("type").eq_ignore_ascii_case("password")
            || of("autocomplete").split_whitespace().any(card)
            || ["autocomplete", "name", "id"]
                .iter()
                .any(|name| names_a_secret(of(name))))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shared() -> Shared {
        let (ours, _theirs) = tokio::io::duplex(1024);
        let (read, write) = tokio::io::split(ours);
        Shared {
            line: Line::new(read, write),
            state: Mutex::default(),
            seen: watch::Sender::default(),
            pictures: watch::Sender::default(),
        }
    }

    #[tokio::test]
    async fn a_live_picture_of_another_size_is_not_shown() {
        let shared = shared();
        shared.event(&json!({
            "method": "Target.attachedToTarget",
            "params": {"sessionId": "page", "targetInfo": {"targetId": "page"}},
        }));
        shared.cast(&mut shared.state(), true);
        // One segment, and then the one that names the size.
        let jpeg = |(width, height): (u16, u16)| {
            let ([w, x], [h, y]) = (width.to_be_bytes(), height.to_be_bytes());
            STANDARD.encode([
                0xFF, 0xD8, 0xFF, 0xE0, 0, 4, 1, 2, 0xFF, 0xC0, 0, 17, 8, h, y, w, x,
            ])
        };
        let now = |jpeg: String| {
            shared.event(&json!({
                "method": "Page.screencastFrame",
                "sessionId": "page",
                "params": {"data": jpeg, "sessionId": 1},
            }));
            shared.pictures.borrow().as_ref().unwrap().number
        };
        assert_eq!(now(jpeg(SIZE)), 1);
        assert_eq!(now(jpeg((1280, 186))), 1);
        assert_eq!(now(jpeg(SIZE)), 2);
        // Better one that jumps than none.
        assert_eq!(now("no JPEG".to_owned()), 3);
    }

    #[tokio::test]
    async fn a_frame_inside_a_frame_belongs_to_its_page() {
        let shared = shared();
        // Who attached it, and its own session.
        for (by, new) in [
            (None, "page"),
            (Some("page"), "frame"),
            (Some("frame"), "inner"),
            (Some("elsewhere"), "stray"),
        ] {
            shared.event(&json!({
                "method": "Target.attachedToTarget",
                "sessionId": by,
                "params": {"sessionId": new, "targetInfo": {"targetId": new}},
            }));
        }
        let frames = shared.state().frames.clone();
        assert_eq!(
            frames,
            HashMap::from(
                [("frame", "page"), ("inner", "page")].map(|(a, b)| (a.into(), b.into()))
            )
        );
    }

    #[tokio::test]
    async fn the_page_before_is_still_that_page_when_it_loads_itself_anew() {
        let page = Page {
            shared: Arc::new(shared()),
            listener: 0,
        };
        let event = |method: &str, params: Value| {
            (page.shared).event(&json!({"method": method, "sessionId": "page", "params": params}));
        };
        page.shared.event(&json!({
            "method": "Target.attachedToTarget",
            "params": {"sessionId": "page", "targetInfo": {"targetId": "page"}},
        }));
        let asks = |words: &str| {
            event(
                "Page.javascriptDialogOpening",
                json!({"type": "confirm", "message": words}),
            );
        };
        let loads = |loader: &str| {
            event(
                "Page.frameNavigated",
                json!({"frame": {"loaderId": loader}}),
            );
        };
        page.answer_with(Answers::Yes);
        page.leave();
        asks("before the answer");
        page.comes(&json!({"result": {"loaderId": "next"}}));
        loads("its own");
        asks("after its own");
        loads("next");
        asks("the next one's");
        let (answered, unlisted) = page.answered();
        let told = answered.iter().map(|(it, yes)| (it.words.as_str(), *yes));
        assert_eq!(told.collect::<Vec<_>>(), [("the next one's", true)]);
        assert_eq!(unlisted, 0);

        // Without the next one, what this page asked counts again, and it got no yes.
        page.leave();
        page.comes(&json!({"result": {"loaderId": "next", "errorText": "net::ERR_ABORTED"}}));
        asks("still here");
        let (answered, _) = page.answered();
        assert_eq!(answered[0].0.words, "still here");
        assert!(!answered[0].1);
    }

    #[test]
    fn secret_fields_are_found_by_what_they_are() {
        // Three inputs of one document, as Chromium flattens them.
        let words = [
            "type",
            "password",
            "hunter2",
            "name",
            "title",
            "Oak",
            "autocomplete",
            "one-time-code",
            "491823",
            "submit",
            "token-button",
        ];
        let snapshot = json!({
            "strings": words,
            "documents": [{"nodes": {
                "backendNodeId": [10, 11, 12, 13],
                "attributes": [[0, 1], [3, 4], [6, 7], [0, 9, 3, 10]],
                "inputValue": {"index": [0, 1, 2, 3], "value": [2, 5, 8, 10]},
                "textValue": {"index": [], "value": []},
            }}],
        });
        assert_eq!(
            secret_fields(&snapshot),
            [(10, "hunter2".to_owned()), (12, "491823".to_owned())]
        );
    }
}
