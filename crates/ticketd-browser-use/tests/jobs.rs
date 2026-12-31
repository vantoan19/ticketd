//! Agents' browsers through the interface that the desktop uses, with the real driver and the real
//! browser. The tests that start one run when `TICKETD_BROWSER_USE_PROGRAMS` names the folder with the
//! programs, and say that they were skipped otherwise.
#![allow(clippy::unwrap_used, clippy::panic)]

use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use ticketd_browser_use::{
    Allowed, AllowedSite, Answer, Asker, BrowserJobs, BrowserView, Control, Ended, Holder, Input,
    MouseAction, MouseButton, Refused, Setup, Stage, Which, Who,
};
use ticketd_core::browser_use::BrowserAction;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    sync::watch,
};
use uuid::Uuid;

const CONTRACT: &str = r#"{"contract":1,"build":"82","record":"/api/issues/{id}"}"#;

const ISSUE: &str = r#"<!doctype html><title>Issue 42</title><h1>Issue 42</h1>
<label>Title <input value="Oak"></label> <button>Save</button>
<label>Password <input type="password" value="made-up-Pa55"></label>
<label>Code <input autocomplete="one-time-code" value="739"></label>
<label>API key <input name="api_key" value="made-up-key-1"></label>
<p>Your key is made-up-key-1. Reset at /reset?token=made-up-token now.</p>
<img alt="Logo" src="http://example.com/logo.png">
<p role="status"></p>
<script>setTimeout(() => { document.querySelector("[role=status]").textContent = "Loaded late"; }, 150);</script>"#;

const ASKING: &str = r#"<!doctype html><title>Asking</title><p id="said"></p>
<script>alert("Read me"); said.textContent = confirm("Delete all?") ? "Deleted" : "Kept";</script>"#;

/// The upper half is a field, the lower half a button.
const TOUCH: &str = r#"<!doctype html><title>Touch</title><style>input, button { position: fixed; left: 0;
width: 100vw; height: 50vh } input { top: 0 } button { top: 50vh }</style><p role="status" id="said"></p>
<input aria-label="Name"><button onclick="said.textContent = 'Pressed by hand'">Press</button>"#;

/// A small site. It keeps the first line of every request.
struct Site {
    origin: String,
    asked: Arc<Mutex<Vec<String>>>,
}

impl Site {
    async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        let asked = Arc::new(Mutex::new(Vec::new()));
        let requests = Arc::clone(&asked);
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let requests = Arc::clone(&requests);
                tokio::spawn(async move {
                    let mut request = vec![0; 8192];
                    let size = stream.read(&mut request).await.unwrap_or(0);
                    let request = String::from_utf8_lossy(&request[..size]).into_owned();
                    let line = request.lines().next().unwrap_or_default().to_owned();
                    let path = line.split(' ').nth(1).unwrap_or_default();
                    let (status, kind, body) = match path {
                        "/.well-known/ticketd-test-site" => {
                            ("200 OK", "application/json", CONTRACT)
                        }
                        "/issues/42" => ("200 OK", "text/html", ISSUE),
                        "/asking" => ("200 OK", "text/html", ASKING),
                        "/touch" => ("200 OK", "text/html", TOUCH),
                        _ => ("404 Not Found", "text/plain", "nothing here"),
                    };
                    requests.lock().unwrap().push(line);
                    let answer = format!(
                        "HTTP/1.1 {status}\r\ncontent-type: {kind}\r\nconnection: close\r\ncontent-length: {}\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = stream.write_all(answer.as_bytes()).await;
                });
            }
        });
        Self { origin, asked }
    }
}

/// An agent in a Turn that ends when the test says so.
#[derive(Clone)]
struct Agent {
    who: Who,
    turn: Arc<watch::Sender<bool>>,
}

impl Agent {
    fn new(chat: &str, turn: u64) -> Self {
        Self {
            who: Who {
                chat: chat.to_owned(),
                agent: None,
                turn,
                message: None,
            },
            turn: Arc::new(watch::Sender::new(true)),
        }
    }
}

impl Asker for Agent {
    fn who(&self) -> Who {
        self.who.clone()
    }

    fn while_allowed<T>(&self, effect: impl FnOnce() -> T) -> Result<T, Refused> {
        let runs = self.turn.borrow();
        if *runs {
            Ok(effect())
        } else {
            Err(Refused::new("turn_over", "The Turn is over."))
        }
    }

    async fn ended(&self) {
        let _ = self.turn.subscribe().wait_for(|runs| !runs).await;
    }
}

struct Desk {
    jobs: BrowserJobs,
    allowed: watch::Sender<Allowed>,
    locked: Arc<AtomicBool>,
    folder: tempfile::TempDir,
    site: Site,
}

fn programs() -> Option<PathBuf> {
    let programs = std::env::var_os("TICKETD_BROWSER_USE_PROGRAMS").map(PathBuf::from);
    if programs.is_none() {
        eprintln!("skipped: TICKETD_BROWSER_USE_PROGRAMS is not set");
    }
    programs
}

impl Desk {
    async fn new(programs: Option<PathBuf>) -> Self {
        let site = Site::start().await;
        let allowed = watch::Sender::new(Allowed {
            on: true,
            sites: vec![AllowedSite {
                origin: site.origin.clone(),
                throwaway: false,
            }],
        });
        let folder = tempfile::tempdir().unwrap();
        let locked = Arc::new(AtomicBool::new(false));
        let jobs = BrowserJobs::start(Setup {
            programs,
            launcher: env!("CARGO_BIN_EXE_ticketd-browser-launcher").into(),
            folder: folder.path().to_owned(),
            allowed: allowed.subscribe(),
            never: None,
            is_locked: Box::new({
                let locked = Arc::clone(&locked);
                move || locked.load(Ordering::Relaxed)
            }),
        });
        Self {
            jobs,
            allowed,
            locked,
            folder,
            site,
        }
    }

    async fn ask(&self, agent: &Agent, action: BrowserAction) -> Answer {
        let answer = self.jobs.answer(agent.clone(), Uuid::new_v4(), action);
        let answer = tokio::time::timeout(Duration::from_secs(60), answer);
        let answer = answer.await.unwrap();
        eprintln!("{:?}\n{}\n", answer.code, answer.text);
        answer
    }

    fn open(&self, path: &str) -> BrowserAction {
        BrowserAction::Open {
            address: format!("{}{path}", self.site.origin),
            purpose: "Read an issue".to_owned(),
            record: None,
            confirm: false,
        }
    }

    fn left(&self) -> usize {
        std::fs::read_dir(self.folder.path()).unwrap().count()
    }

    fn views(&self) -> Vec<BrowserView> {
        self.jobs.browsers().borrow().clone()
    }

    fn stages(&self) -> Vec<Stage> {
        self.views().iter().map(|view| view.stage).collect()
    }

    /// Until the browser is as it should be.
    async fn see(&self, right: impl Fn(&BrowserView) -> bool) -> BrowserView {
        let mut views = self.jobs.browsers();
        let seen = views.wait_for(|views| views.last().is_some_and(&right));
        let seen = tokio::time::timeout(Duration::from_secs(5), seen).await;
        seen.unwrap().unwrap().last().unwrap().clone()
    }

    fn click(&self, id: Uuid, number: u64, y: f64) -> Result<(), Refused> {
        for (action, buttons) in [(MouseAction::Down, 1), (MouseAction::Up, 0)] {
            let input = Input::Mouse {
                action,
                x: 0.5,
                y,
                button: MouseButton::Left,
                buttons,
                clicks: 1,
                modifiers: 0,
            };
            self.jobs.input(id, number, &input)?;
        }
        Ok(())
    }

    fn write(&self, id: Uuid, number: u64, letters: &str) {
        for letter in letters.chars() {
            for down in [true, false] {
                let input = Input::Key {
                    down,
                    key: letter.to_string(),
                    code: String::new(),
                    text: Some(letter.to_string()),
                    number: 0,
                    repeats: false,
                    modifiers: 0,
                };
                self.jobs.input(id, number, &input).unwrap();
            }
        }
    }
}

fn snapshot(find: Option<&str>) -> BrowserAction {
    BrowserAction::Snapshot {
        part: None,
        find: find.map(str::to_owned),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_agent_opens_reads_waits_and_closes() {
    let Some(programs) = programs() else { return };
    let desk = Desk::new(Some(programs)).await;
    let agent = Agent::new("chat", 1);

    let status = desk.ask(&agent, BrowserAction::Status).await;
    assert!(status.text.contains(&desk.site.origin));
    assert!(status.text.contains("You have no browser open"));
    assert_eq!(desk.left(), 0);

    let open = desk.ask(&agent, desk.open("/issues/42")).await;
    assert_eq!(open.code, None);
    for expected in [
        "Build 82, you can only read",
        "\"Issue 42\":\nheading \"Issue 42\" [e",
        "textbox \"Title\" = \"Oak\" [e",
        "button \"Save\" [e",
        // Settled: this came after the page had loaded.
        "status: Loaded late",
        "/reset?token=[hidden] now",
        "example.com:80",
    ] {
        assert!(open.text.contains(expected), "{expected}");
    }
    for secret in ["made-up-Pa55", "739", "made-up-key-1", "made-up-token"] {
        assert!(!open.text.contains(secret), "{secret}");
    }
    assert!(open.text.len() < 5000);

    let found = desk.ask(&agent, snapshot(Some("save"))).await;
    assert!(found.text.contains("button \"Save\""));
    assert!(!found.text.contains("Title"));

    let wait = BrowserAction::Wait {
        expect: Some("Saved".to_owned()),
        seconds: 1,
    };
    let wait = desk.ask(&agent, wait).await;
    assert_eq!(wait.code, Some("not_there"));
    assert!(wait.text.contains("nothing changed since your last look"));

    assert_eq!(desk.stages(), [Stage::Open]);
    assert_eq!(desk.left(), 1);
    let close = desk.ask(&agent, BrowserAction::Close).await;
    assert_eq!(close.code, None);
    assert_eq!(desk.left(), 0);
    assert_eq!(desk.stages(), [Stage::Ended(Ended::Closed)]);
    let after = desk.ask(&agent, snapshot(None)).await;
    assert_eq!(after.code, Some("no_browser"));
    let asked = desk.site.asked.lock().unwrap().clone();
    assert!(
        asked.iter().all(|line| line.starts_with("GET /")),
        "{asked:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_page_that_asks_gets_no_unless_the_agent_said_yes() {
    let Some(programs) = programs() else { return };
    let desk = Desk::new(Some(programs)).await;
    let agent = Agent::new("chat", 1);
    let no = desk.ask(&agent, desk.open("/asking")).await;
    assert!(no.text.contains("Kept"));
    assert!(no.text.contains("\"Read me\""));
    assert!(no.text.contains("\"Delete all?\", and ticketd answered no"));
    let BrowserAction::Open {
        address,
        purpose,
        record,
        ..
    } = desk.open("/asking")
    else {
        panic!("an open");
    };
    let yes = desk
        .ask(
            &agent,
            BrowserAction::Open {
                address,
                purpose,
                record,
                confirm: true,
            },
        )
        .await;
    assert!(yes.text.contains("Deleted"));
    desk.jobs.end(Which::All, Ended::Quitting).await;
    assert_eq!(desk.left(), 0);
    let late = desk.ask(&agent, desk.open("/asking")).await;
    assert_eq!(late.code, Some("stopped"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_browser_ends_with_its_turn_and_its_text_with_it() {
    let Some(programs) = programs() else { return };
    let desk = Desk::new(Some(programs)).await;
    let agent = Agent::new("chat", 1);
    let id = Uuid::new_v4();
    let open = desk
        .jobs
        .answer(agent.clone(), id, desk.open("/issues/42"))
        .await;
    let again = desk
        .jobs
        .answer(agent.clone(), id, desk.open("/issues/42"))
        .await;
    assert_eq!(open, again);
    let other = desk.jobs.answer(agent.clone(), id, snapshot(None)).await;
    assert_eq!(other.code, Some("other_request"));

    let mut views = desk.jobs.browsers();
    agent.turn.send_replace(false);
    let ended = views.wait_for(|views| views[0].stage == Stage::Ended(Ended::TurnOver));
    tokio::time::timeout(Duration::from_secs(1), ended)
        .await
        .unwrap()
        .unwrap();

    // The next Turn of the same Chat learns what happened, and nothing of the page.
    let next = Agent::new("chat", 2);
    let earlier = desk.ask(&next, BrowserAction::Result { id }).await;
    assert!(earlier.text.contains("Build 82"));
    assert!(!earlier.text.contains("Issue 42"));
    let another = Agent::new("another chat", 1);
    let refused = desk.ask(&another, BrowserAction::Result { id }).await;
    assert_eq!(refused.code, Some("unknown_request"));
    desk.jobs.end(Which::All, Ended::Quitting).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_person_takes_over_and_only_their_hand_back_lets_the_agent_in() {
    let Some(programs) = programs() else { return };
    let desk = Desk::new(Some(programs)).await;
    let agent = Agent::new("chat", 1);
    desk.ask(&agent, desk.open("/touch")).await;
    let view = desk.see(|view| view.title == "Touch").await;
    let id = view.id;
    assert_eq!(
        desk.click(id, view.number, 0.75).unwrap_err().code,
        "not_yours"
    );

    let mut pictures = desk.jobs.pictures(id).unwrap();
    let mut first = pictures.next().await.unwrap();
    while first.is_none() {
        first = tokio::time::timeout(Duration::from_secs(5), pictures.next())
            .await
            .unwrap()
            .unwrap();
    }
    assert!(first.unwrap().jpeg.len() > 1000);

    assert_eq!(desk.jobs.control(id, Control::TakeOver).await, Ok(None));
    let mine = desk.see(|view| view.holder == Holder::Person).await;
    assert!(mine.closes_at.is_some());
    let kept_out = desk.ask(&agent, snapshot(None)).await;
    assert_eq!(kept_out.code, Some("taken_over"));
    desk.click(id, mine.number, 0.25).unwrap();
    desk.write(id, mine.number, "Hi");
    desk.click(id, mine.number, 0.75).unwrap();
    assert_eq!(desk.jobs.control(id, Control::GiveBack).await, Ok(None));
    assert_eq!(
        desk.click(id, mine.number, 0.75).unwrap_err().code,
        "not_yours"
    );
    let seen = desk.ask(&agent, snapshot(None)).await;
    assert!(seen.text.contains("textbox \"Name\" = \"Hi\""));
    assert!(seen.text.contains("status: Pressed by hand"));

    // The Turn ends while the page is held. Only the Turn that the hand back starts gets it.
    desk.jobs.control(id, Control::Pause).await.unwrap();
    let paused = desk.ask(&agent, desk.open("/issues/42")).await;
    assert_eq!(paused.code, Some("paused"));
    agent.turn.send_replace(false);
    let message = desk.jobs.control(id, Control::GiveBack).await.unwrap();
    assert!(message.is_some());
    desk.see(|view| view.returning).await;
    let mut next = Agent::new("chat", 2);
    next.who.message = Some(Uuid::new_v4());
    assert_eq!(desk.ask(&next, snapshot(None)).await.code, Some("held"));
    let mut next = Agent::new("chat", 3);
    next.who.message = message;
    let back = desk.ask(&next, snapshot(None)).await;
    assert!(back.text.contains("textbox \"Name\" = \"Hi\""));
    desk.see(|view| view.holder == Holder::Agent && !view.returning)
        .await;

    desk.jobs.control(id, Control::Stop).await.unwrap();
    assert_eq!(desk.stages(), [Stage::Ended(Ended::Stopped)]);
    assert_eq!(desk.left(), 0);
    while pictures.next().await.is_some() {}
    let again = desk.ask(&next, desk.open("/touch")).await;
    assert_eq!(again.code, Some("stopped"));
}

#[tokio::test(flavor = "multi_thread")]
async fn taking_a_site_back_closes_its_browser() {
    let Some(programs) = programs() else { return };
    let desk = Desk::new(Some(programs)).await;
    let agent = Agent::new("chat", 1);
    desk.ask(&agent, desk.open("/issues/42")).await;
    desk.allowed.send_modify(|allowed| allowed.sites.clear());
    desk.see(|view| view.stage == Stage::Ended(Ended::NotAllowed))
        .await;
    let after = desk.ask(&agent, snapshot(None)).await;
    assert_eq!(after.code, Some("not_allowed"));
    desk.jobs.end(Which::All, Ended::Quitting).await;
    assert_eq!(desk.left(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_locked_computer_has_no_browser() {
    let Some(programs) = programs() else { return };
    let desk = Desk::new(Some(programs)).await;
    let agent = Agent::new("chat", 1);
    desk.ask(&agent, desk.open("/issues/42")).await;
    let view = desk.see(|view| view.title == "Issue 42").await;
    // Whoever holds the page has left it too.
    desk.jobs.control(view.id, Control::TakeOver).await.unwrap();
    desk.locked.store(true, Ordering::Relaxed);
    desk.see(|view| view.stage == Stage::Ended(Ended::Locked))
        .await;
    for asked in [snapshot(None), desk.open("/issues/42")] {
        let told = desk.ask(&agent, asked).await;
        assert_eq!(told.code, Some("stopped"));
        assert!(told.text.contains("Windows was locked"));
    }
    let next = Agent::new("chat", 2);
    let told = desk.ask(&next, desk.open("/issues/42")).await;
    assert_eq!(told.code, Some("stopped"));
}

#[tokio::test(flavor = "multi_thread")]
async fn what_the_person_did_not_allow_opens_nothing() {
    let nowhere = std::env::temp_dir().join("no-programs-here");
    let desk = Desk::new(Some(nowhere)).await;
    let agent = Agent::new("chat", 1);
    let open = |address: &str| BrowserAction::Open {
        address: address.to_owned(),
        purpose: "Look".to_owned(),
        record: None,
        confirm: false,
    };
    for address in ["http://localhost:1/", "https://example.com/", "file:///C:/"] {
        let answer = desk.ask(&agent, open(address)).await;
        assert_eq!(answer.code, Some("not_allowed"), "{address}");
    }
    // Allowed, but the pinned programs aren't there. No other browser is used instead.
    let answer = desk.ask(&agent, desk.open("/issues/42")).await;
    assert_eq!(answer.code, Some("no_programs"));
    desk.allowed.send_modify(|allowed| allowed.on = false);
    let answer = desk.ask(&agent, desk.open("/issues/42")).await;
    assert_eq!(answer.code, Some("off"));
    assert_eq!(desk.left(), 0);
}
