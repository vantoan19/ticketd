//! Agents' browsers through the interface that the desktop uses, with the real driver and the real
//! browser. The tests that start one are ignored: they need `TICKETD_BROWSER_USE_PROGRAMS`, the folder
//! with the programs.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

use sysinfo::{Pid, ProcessesToUpdate, System};
use ticketd_browser_use::{
    Allowed, AllowedSite, Answer, Asker, BrowserJobs, BrowserView, Control, Ended, Holder, Input,
    Install, InstallState, May, MouseAction, MouseButton, Pictures, Refused, Setup, Source, Stage,
    Verdict, Which, Who,
};
use ticketd_core::browser_use::{BrowserAction, KeepOn, LONGEST_WAIT_SECONDS, Reference};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::{TcpListener, TcpStream},
    sync::{Semaphore, SemaphorePermit, watch},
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

/// Its image never comes.
const UNFINISHED: &str =
    r#"<!doctype html><title>Unfinished</title><h1>Slow issue</h1><img src="/never">"#;

/// Its one button shows a person something private.
const PRIVATE: &str = r#"<!doctype html><title>Private</title><style>button { position: fixed; inset: 0;
width: 100vw; height: 100vh }</style><button onclick="alert('Your recovery code is 4471'); new Image().src =
'http://private.example/seen'; window.open('http://private.example/window'); Object.assign(
document.createElement('a'), {href: 'data:,x', download: 'recovery-4471.txt'}).click();
location = 'ticketd-private:x'">Show</button>"#;

/// Without a title, so that Chromium makes one of the address.
const UNTITLED: &str = r#"<!doctype html><h1>Reset</h1>"#;

/// The upper half is a field, the lower half a button.
const TOUCH: &str = r#"<!doctype html><title>Touch</title><style>input, button { position: fixed; left: 0;
width: 100vw; height: 50vh } input { top: 0 } button { top: 50vh }</style><p role="status" id="said"></p>
<input aria-label="Name"><button onclick="said.textContent = 'Pressed by hand'">Press</button>"#;

/// Its address ends in the token that its hidden field holds. Its address changes later, on its own.
const RESET: &str = r##"<!doctype html><title>Reset</title><h1>Reset</h1>
<input type="hidden" name="token" value="made-up-reset-7">
<script>setTimeout(() => history.replaceState(null, "", location.pathname + "#again"), 1500);</script>"##;

/// Its address changes by itself, to one that no look has seen.
const MOVES: &str = r#"<!doctype html><title>Moves</title>
<script>setTimeout(() => history.replaceState(null, "", "/moved/made-up-later-9"), 3000);</script>"#;

const ALERTS: &str = r#"<!doctype html><title>Alerts</title>
<script>for (let i = 0; i < 30; i++) alert("Notice " + i);</script><p>Done</p>"#;

/// After a while its field holds something else. A page doesn't tell of that.
const TYPED: &str = r#"<!doctype html><title>Typed</title><input aria-label="Name" value="Oak">
<script>setTimeout(() => { document.querySelector("input").value = "Birch"; }, 3000);</script>"#;

/// Changes by itself, all the time.
const TICKING: &str = r#"<!doctype html><title>Ticking</title><h1 id="time"></h1>
<script>setInterval(() => time.textContent = performance.now(), 200);</script>"#;

/// Everything that can make an answer long: a title, fields and their labels, dialogs whose words grow
/// when they are quoted, and addresses that ticketd refuses.
const LONG_PAGE: &str = r#"<!doctype html><body><script>
const long = "long ".repeat(60);
document.title = long.repeat(10);
for (let i = 0; i < 30; i++) alert("\u0001".repeat(300) + i);
for (let i = 0; i < 200; i++)
  document.body.insertAdjacentHTML("beforeend", `<label>Field ${i} ${long}<input value="${long}"></label>`);
for (let i = 0; i < 40; i++) new Image().src = `http://${"a".repeat(60)}.host${i}.example/`;
</script>"#;

/// Loaded only after its picture, which takes a while.
const LATER: &str = r#"<!doctype html><title>Later</title><img src="/slow" alt="">
<script>onload = () => document.body.append("All here");</script>"#;

/// Its password and its address are long and alike. Looking for the one in the other letter by letter takes
/// hours.
const ENDLESS: &str = r#"<!doctype html><title>Endless</title><h1>Endless</h1><input type="password">
<script>document.querySelector("input").value = "a".repeat(location.search.slice(1)) + "b";
location.hash = "a".repeat(1900000);</script>"#;

const SLOW: &str = "<!doctype html><title>Slow</title><p>Too late</p>";

/// Its title changes without a navigation, which Chromium tells nobody.
const RENAMED: &str = r#"<!doctype html><title>Before</title>
<script>setTimeout(() => { document.title = "After"; }, 1500);</script>"#;

/// Its worker starts after the page has loaded, between two steps of the agent.
const WORKER: &str = r#"<!doctype html><title>Worker</title><p role="status" id="said"></p>
<script>onload = () => setTimeout(() => {
new Worker(URL.createObjectURL(new Blob(['postMessage("Worker answered")'])))
  .onmessage = (message) => said.textContent = message.data;
}, 1000);</script>"#;

const OTHER_ISSUE: &str = r#"<!doctype html><title>Issue 43</title><h1>Issue 43</h1>"#;

/// Asks its site every few milliseconds.
const POLLING: &str = r#"<!doctype html><title>Polling</title><h1>Polling</h1>
<script>setInterval(() => fetch("/beat"), 5);</script>"#;

/// Saves by itself, a moment after it has said so.
const SAVING: &str = r#"<!doctype html><title>Saving</title><h1>Saving</h1><img src="/never">
<script>fetch("/armed"); setTimeout(() => fetch("/saved", { method: "POST" }), 200);</script>"#;

/// Loads its data with POST, after as many milliseconds as its address says.
const QUERY: &str = r#"<!doctype html><title>Query</title><p id="said">Loading</p>
<script>setTimeout(() => fetch("/graphql?token=made-up-token", { method: "POST" })
  .then((answer) => { said.textContent = answer.ok ? "Loaded" : "No data"; }), location.hash.slice(1));</script>"#;

/// A small site. It keeps the first line of every request.
struct Site {
    origin: String,
    asked: Arc<Mutex<Vec<String>>>,
    /// Makes the site take a second to say what it is.
    slow: Arc<AtomicBool>,
    /// The site has no ticketd file.
    bare: Arc<AtomicBool>,
}

impl Site {
    async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        let asked = Arc::new(Mutex::new(Vec::new()));
        let requests = Arc::clone(&asked);
        let slow = Arc::new(AtomicBool::new(false));
        let slowly = Arc::clone(&slow);
        let bare = Arc::new(AtomicBool::new(false));
        let without = Arc::clone(&bare);
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let requests = Arc::clone(&requests);
                let slowly = Arc::clone(&slowly);
                let without = Arc::clone(&without);
                tokio::spawn(async move {
                    let mut request = vec![0; 8192];
                    let size = stream.read(&mut request).await.unwrap_or(0);
                    let request = String::from_utf8_lossy(&request[..size]).into_owned();
                    let line = request.lines().next().unwrap_or_default().to_owned();
                    let path = line.split(' ').nth(1).unwrap_or_default();
                    let (status, kind, body) = match path {
                        "/.well-known/ticketd-test-site" if !without.load(Ordering::Relaxed) => {
                            ("200 OK", "application/json", CONTRACT)
                        }
                        "/issues/42" => ("200 OK", "text/html", ISSUE),
                        "/query" => ("200 OK", "text/html", QUERY),
                        "/issues/43" => ("200 OK", "text/html", OTHER_ISSUE),
                        "/polling" => ("200 OK", "text/html", POLLING),
                        "/saving" => ("200 OK", "text/html", SAVING),
                        "/asking" => ("200 OK", "text/html", ASKING),
                        "/touch" => ("200 OK", "text/html", TOUCH),
                        "/typed" => ("200 OK", "text/html", TYPED),
                        "/slow" => ("200 OK", "text/html", SLOW),
                        "/endless?200000" | "/endless?300000" => ("200 OK", "text/html", ENDLESS),
                        "/ticking" => ("200 OK", "text/html", TICKING),
                        "/long" => ("200 OK", "text/html", LONG_PAGE),
                        "/later" => ("200 OK", "text/html", LATER),
                        "/unfinished" => ("200 OK", "text/html", UNFINISHED),
                        "/worker" => ("200 OK", "text/html", WORKER),
                        "/renamed" => ("200 OK", "text/html", RENAMED),
                        "/private" => ("200 OK", "text/html", PRIVATE),
                        "/alerts" => ("200 OK", "text/html", ALERTS),
                        "/moves" => ("200 OK", "text/html", MOVES),
                        "/reset-password/made-up-reset-7" => ("200 OK", "text/html", RESET),
                        "/reset?token=made-up-token" => ("200 OK", "text/html", UNTITLED),
                        _ => ("404 Not Found", "text/plain", "nothing here"),
                    };
                    let wait = match path {
                        "/slow" => 3,
                        "/.well-known/ticketd-test-site" if slowly.load(Ordering::Relaxed) => 1,
                        "/never" => 3600,
                        _ => 0,
                    };
                    requests.lock().unwrap().push(line.clone());
                    tokio::time::sleep(Duration::from_secs(wait)).await;
                    let answer = format!(
                        "HTTP/1.1 {status}\r\ncontent-type: {kind}\r\nconnection: close\r\ncontent-length: {}\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = stream.write_all(answer.as_bytes()).await;
                });
            }
        });
        Self {
            origin,
            asked,
            slow,
            bare,
        }
    }
}

type Then = Box<dyn FnOnce() + Send>;

/// An agent in a Turn that ends when the test says so.
#[derive(Clone)]
struct Agent {
    who: Who,
    turn: Arc<watch::Sender<bool>>,
    /// What the person answers, one question after the other. Without one they don't answer.
    answers: Arc<watch::Sender<Vec<Verdict>>>,
    questions: Arc<AtomicUsize>,
    /// Runs once, right before the first thing that ticketd does with the right after an answer.
    after_answer: Arc<Mutex<Option<Then>>>,
    answered: Arc<AtomicBool>,
    /// What the person says about keeping pictures. Without one they don't answer.
    keeps: Arc<watch::Sender<Option<bool>>>,
    /// The last request about keeping.
    keeping: Arc<Mutex<Option<Uuid>>>,
    /// The name and record of each File.
    kept: Arc<Mutex<Vec<(String, KeepOn)>>>,
    /// While it is set, no File gets finished.
    stuck: Arc<AtomicBool>,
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
            answers: Arc::default(),
            questions: Arc::default(),
            after_answer: Arc::default(),
            answered: Arc::default(),
            keeps: Arc::default(),
            keeping: Arc::default(),
            kept: Arc::default(),
            stuck: Arc::default(),
        }
    }

    fn will_hear(self, verdict: Verdict) -> Self {
        self.answers.send_modify(|answers| answers.push(verdict));
        self
    }

    fn questions(&self) -> usize {
        self.questions.load(Ordering::Relaxed)
    }
}

impl Asker for Agent {
    fn who(&self) -> Who {
        self.who.clone()
    }

    fn while_allowed<T>(&self, effect: impl FnOnce() -> T) -> Result<T, Refused> {
        if self.answered.load(Ordering::Relaxed)
            && let Some(then) = self.after_answer.lock().unwrap().take()
        {
            then();
        }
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

    async fn may_use(&self, _: Uuid, _: &str, _: &str) -> Result<Verdict, Refused> {
        self.questions.fetch_add(1, Ordering::Relaxed);
        let mut answers = self.answers.subscribe();
        let _ = answers.wait_for(|answers| !answers.is_empty()).await;
        let mut verdict = Verdict::No;
        self.answers
            .send_modify(|answers| verdict = answers.remove(0));
        self.answered.store(true, Ordering::Relaxed);
        Ok(verdict)
    }

    async fn may_keep(
        &self,
        request: Uuid,
        _: &str,
        _: usize,
        _: &KeepOn,
    ) -> Result<bool, Refused> {
        *self.keeping.lock().unwrap() = Some(request);
        self.questions.fetch_add(1, Ordering::Relaxed);
        let mut keeps = self.keeps.subscribe();
        let yes = keeps.wait_for(Option::is_some).await;
        Ok(yes.is_ok_and(|yes| *yes == Some(true)))
    }

    async fn keep(
        &self,
        _: String,
        name: String,
        png: Vec<u8>,
        on: &KeepOn,
    ) -> Result<String, Refused> {
        assert!(png.starts_with(b"\x89PNG"));
        while self.stuck.load(Ordering::Relaxed) {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let mut kept = self.kept.lock().unwrap();
        kept.push((name, on.clone()));
        Ok(format!("file-{}", kept.len()))
    }
}

/// Every wait here is for something that happens. This only ends a test that hangs, also on a busy
/// computer.
const HANGS: Duration = Duration::from_secs(60);

/// Every desk can start two browsers, and dozens at once only make each other late.
static DESKS: Semaphore = Semaphore::const_new(4);

struct Desk {
    _place: SemaphorePermit<'static>,
    jobs: BrowserJobs,
    allowed: watch::Sender<Allowed>,
    locked: Arc<AtomicBool>,
    folder: tempfile::TempDir,
    site: Site,
}

fn programs() -> PathBuf {
    std::env::var_os("TICKETD_BROWSER_USE_PROGRAMS")
        .expect("TICKETD_BROWSER_USE_PROGRAMS names the folder with the programs")
        .into()
}

impl Desk {
    async fn new(programs: Option<PathBuf>) -> Self {
        let launcher = env!("CARGO_BIN_EXE_ticketd-browser-launcher").into();
        Self::launching(programs.map(Source::Folder), launcher).await
    }

    async fn launching(programs: Option<Source>, launcher: PathBuf) -> Self {
        let place = DESKS.acquire().await.unwrap();
        let site = Site::start().await;
        let allowed = watch::Sender::new(Allowed {
            on: true,
            sites: vec![AllowedSite {
                origin: site.origin.clone(),
                may: May::Look,
                throwaway: false,
                pictures: false,
            }],
        });
        let folder = tempfile::tempdir().unwrap();
        let locked = Arc::new(AtomicBool::new(false));
        let jobs = BrowserJobs::start(Setup {
            programs,
            launcher,
            folder: folder.path().to_owned(),
            allowed: allowed.subscribe(),
            never: None,
            is_locked: Box::new({
                let locked = Arc::clone(&locked);
                move || locked.load(Ordering::Relaxed)
            }),
        });
        Self {
            _place: place,
            jobs,
            allowed,
            locked,
            folder,
            site,
        }
    }

    async fn ask(&self, agent: &Agent, action: BrowserAction) -> Answer {
        let answer = self.jobs.answer(agent.clone(), Uuid::new_v4(), action);
        let answer = tokio::time::timeout(HANGS, answer);
        let answer = answer.await.unwrap();
        eprintln!("{:?}\n{}\n", answer.code, answer.text);
        answer
    }

    fn allow(&self, origin: &str) {
        self.allowed.send_modify(|allowed| {
            allowed.sites.push(AllowedSite {
                origin: origin.to_owned(),
                may: May::Look,
                throwaway: false,
                pictures: false,
            });
        });
    }

    /// Nothing is allowed, so the person is asked.
    fn disallow(&self) {
        self.allowed.send_modify(|allowed| allowed.sites.clear());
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
        let seen = tokio::time::timeout(HANGS, seen).await;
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

/// The processes of the browsers whose folder lies in `folder`. This test started them.
#[cfg(windows)]
fn browser_processes(folder: &std::path::Path) -> Vec<Pid> {
    let mut system = sysinfo::System::new().unwrap();
    system.refresh_processes_specifics(
        sysinfo::ProcessesToUpdate::All,
        true,
        sysinfo::ProcessRefreshKind::nothing().with_cmd(sysinfo::UpdateKind::Always),
    );
    let folder = folder.file_name().unwrap().to_str().unwrap();
    let ids: Vec<Pid> = system
        .processes()
        .values()
        .filter(|process| {
            process.name().to_string_lossy().starts_with("chrome")
                && process
                    .cmd()
                    .iter()
                    .any(|word| word.to_string_lossy().contains(folder))
        })
        .map(|process| process.pid())
        .collect();
    assert!(!ids.is_empty());
    ids
}

/// Stops the browser's processes where they are, so that it answers nothing. Their end still works.
#[cfg(windows)]
fn hang(folder: &std::path::Path) {
    tell_processes(folder, "NtSuspendProcess");
}

#[cfg(windows)]
fn tell_processes(folder: &std::path::Path, tell: &str) {
    let ids: Vec<String> = (browser_processes(folder).iter())
        .map(Pid::to_string)
        .collect();
    let script = format!(
        "$n = Add-Type -PassThru -Name N -Namespace T -MemberDefinition \
         '[DllImport(\"ntdll.dll\")] public static extern int {tell}(IntPtr h);'; \
         Get-Process -Id {} -ErrorAction SilentlyContinue | \
         ForEach-Object {{ [void]$n::{tell}($_.Handle) }}",
        ids.join(",")
    );
    let done = std::process::Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .status()
        .unwrap();
    assert!(done.success());
}

#[cfg(windows)]
#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires the pinned programs in TICKETD_BROWSER_USE_PROGRAMS; run explicitly with --include-ignored"]
async fn a_lost_picture_stays_lost_while_nobody_watches() {
    let programs = programs();
    let desk = Desk::new(Some(programs)).await;
    desk.allowed
        .send_modify(|allowed| allowed.sites[0].pictures = true);
    let agent = Agent::new("chat", 1);
    let open = desk.ask(&agent, desk.open("/issues/42")).await;
    let noted = reference(&open.text, "button \"Save\"");
    let picture = BrowserAction::Screenshot {
        part: Some(noted),
        scale: 1,
    };
    assert_eq!(desk.ask(&agent, picture.clone()).await.code, None);
    let id = desk.see(|view| view.live).await.id;
    let watching = desk.jobs.pictures(id).unwrap();
    let job = std::fs::read_dir(desk.folder.path()).unwrap().next();
    hang(&job.unwrap().unwrap().path());
    let mut views = desk.jobs.browsers();
    let lost = views.wait_for(|views| views.iter().any(|view| !view.live));
    let lost = tokio::time::timeout(HANGS, lost).await;
    drop(lost.unwrap().unwrap());

    drop(watching);
    // Longer than the wait between two looks at the browser.
    tokio::time::sleep(Duration::from_secs(5)).await;
    assert!(!desk.views()[0].live);

    // The page answers again. What the agent noted before is not used until it has looked again.
    let job = std::fs::read_dir(desk.folder.path()).unwrap().next();
    tell_processes(&job.unwrap().unwrap().path(), "NtResumeProcess");
    let old = desk.ask(&agent, picture.clone()).await;
    assert_eq!(old.code, Some("old_reference"));
    assert_eq!(desk.ask(&agent, snapshot(None)).await.code, None);
    assert_eq!(desk.ask(&agent, picture).await.code, None);
    desk.jobs.end(Which::All, Ended::Quitting).await;
}

/// The reference of the first line that starts like this.
fn reference(text: &str, line: &str) -> Reference {
    let (_, after) = text.split_once(&format!("{line} [")).unwrap();
    after.split_once(']').unwrap().0.parse().unwrap()
}

fn snapshot(find: Option<&str>) -> BrowserAction {
    BrowserAction::Snapshot {
        part: None,
        find: find.map(str::to_owned),
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires the pinned programs in TICKETD_BROWSER_USE_PROGRAMS; run explicitly with --include-ignored"]
async fn an_agent_opens_reads_waits_and_closes() {
    let programs = programs();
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
#[ignore = "requires the pinned programs in TICKETD_BROWSER_USE_PROGRAMS; run explicitly with --include-ignored"]
async fn a_page_that_asks_gets_no_unless_the_agent_said_yes() {
    let programs = programs();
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
#[ignore = "requires the pinned programs in TICKETD_BROWSER_USE_PROGRAMS; run explicitly with --include-ignored"]
async fn a_page_that_never_finishes_loading_is_read_anyway() {
    let programs = programs();
    let desk = Desk::new(Some(programs)).await;
    let agent = Agent::new("chat", 1);
    let slow = desk.ask(&agent, desk.open("/unfinished")).await;
    assert_eq!(slow.code, None);
    assert!(slow.text.contains("still loading"));
    assert!(slow.text.contains("heading \"Slow issue\""));
    // The page itself never comes. Nothing is read, and the browser stays usable.
    let never = desk.ask(&agent, desk.open("/never")).await;
    assert_eq!(never.code, Some("loading"));
    assert!(!never.text.contains("Slow issue"));
    let look = desk.ask(&agent, snapshot(None)).await;
    assert_eq!(look.code, Some("loading"));
    let wait = BrowserAction::Wait {
        expect: None,
        seconds: 1,
    };
    assert_eq!(desk.ask(&agent, wait).await.code, Some("loading"));
    let next = desk.ask(&agent, desk.open("/issues/42")).await;
    assert!(next.text.contains("heading \"Issue 42\""));
    assert!(!next.text.contains("still loading"));
    assert_eq!(desk.stages(), [Stage::Open]);
    desk.jobs.end(Which::All, Ended::Quitting).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires the pinned programs in TICKETD_BROWSER_USE_PROGRAMS; run explicitly with --include-ignored"]
async fn a_wait_finds_a_change_that_the_page_does_not_tell_of() {
    let programs = programs();
    let desk = Desk::new(Some(programs)).await;
    let agent = Agent::new("chat", 1);
    desk.ask(&agent, desk.open("/typed")).await;
    let wait = BrowserAction::Wait {
        expect: Some("Birch".to_owned()),
        seconds: 30,
    };
    let started = Instant::now();
    assert_eq!(desk.ask(&agent, wait).await.code, None);
    // At a look in between, not at the last one.
    assert!(started.elapsed() < Duration::from_secs(25));
    desk.jobs.end(Which::All, Ended::Quitting).await;
}

/// What the drivers of the desk's browsers keep about their background programs.
fn driver_files(desk: &Desk, kind: &str) -> Vec<PathBuf> {
    let entries = |folder: &Path| {
        (std::fs::read_dir(folder).into_iter().flatten().flatten())
            .map(|entry| entry.path())
            .collect::<Vec<_>>()
    };
    (entries(desk.folder.path()).iter())
        .flat_map(|job| entries(job))
        .filter(|file| file.extension().is_some_and(|it| it == kind))
        .collect()
}

/// Stands between the driver's command and its background program, which lives on and keeps its
/// line to the browser, as after a warning that costs it an answer. With `passed_on` the step
/// still happens.
async fn lose_the_answers(desk: &Desk, passed_on: bool) {
    lose_answers(desk, passed_on, None).await;
}

/// With `early`, the answer is lost that long after the step was passed on, while it still runs.
async fn lose_answers(desk: &Desk, passed_on: bool, early: Option<Duration>) {
    for file in driver_files(desk, "port") {
        let port: u16 = std::fs::read_to_string(&file)
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        let relay = TcpListener::bind("127.0.0.1:0").await.unwrap();
        std::fs::write(&file, relay.local_addr().unwrap().port().to_string()).unwrap();
        tokio::spawn(async move {
            while let Ok((stream, _)) = relay.accept().await {
                let mut command = String::new();
                let mut stream = BufReader::new(stream);
                let read = stream.read_line(&mut command).await;
                if passed_on && read.is_ok_and(|size| size > 0) {
                    let mut program = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
                    program.write_all(command.as_bytes()).await.unwrap();
                    // All that the step asks of the browser is answered before its own answer is lost.
                    let mut answer = String::new();
                    let mut program = BufReader::new(program);
                    let answered = program.read_line(&mut answer);
                    match early {
                        None => drop(answered.await),
                        Some(early) => {
                            drop(tokio::time::timeout(early, answered).await);
                            drop(stream);
                            // The background program goes on with its step.
                            let _ = program.read_line(&mut answer).await;
                        }
                    }
                }
            }
        });
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires the pinned programs in TICKETD_BROWSER_USE_PROGRAMS; run explicitly with --include-ignored"]
async fn a_lost_answer_of_the_driver_hides_nothing_that_ticketd_can_see() {
    let programs = programs();
    let desk = Desk::new(Some(programs)).await;
    let agent = Agent::new("chat", 1);
    desk.ask(&agent, desk.open("/issues/42")).await;
    // Opening may have changed something: it is not tried again, and the page is read as it is.
    lose_the_answers(&desk, true).await;
    let open = desk.ask(&agent, desk.open("/slow")).await;
    assert_eq!(open.code, None);
    assert!(open.text.contains("Too late"));
    // Reading changes nothing: once more with a new driver.
    lose_the_answers(&desk, false).await;
    let look = desk.ask(&agent, snapshot(None)).await;
    assert_eq!(look.code, None);
    assert!(look.text.contains("Too late"));
    // Here only the answer to the empty page on the way is lost, and nothing was asked for yet.
    lose_the_answers(&desk, true).await;
    let open = desk.ask(&agent, desk.open("/slow#part")).await;
    assert_eq!(open.code, Some("not_loaded"), "{}", open.text);
    let slow = (desk.site.asked.lock().unwrap().iter())
        .filter(|line| line.starts_with("GET /slow"))
        .count();
    assert_eq!(slow, 1);
    desk.jobs.end(Which::All, Ended::Quitting).await;
    assert_eq!(desk.left(), 0);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires the pinned programs in TICKETD_BROWSER_USE_PROGRAMS; run explicitly with --include-ignored"]
async fn a_lost_answer_to_open_does_not_report_a_half_loaded_page_as_open() {
    let programs = programs();
    let desk = Desk::new(Some(programs)).await;
    let agent = Agent::new("chat", 1);
    for (path, expected) in [("/later", "All here"), ("/unfinished", "still loading")] {
        desk.ask(&agent, desk.open("/issues/42")).await;
        lose_answers(&desk, true, Some(Duration::from_secs(1))).await;
        let open = desk.ask(&agent, desk.open(path)).await;
        assert_eq!(open.code, None, "{path}");
        assert!(open.text.contains(expected), "{path}");
    }
    desk.jobs.end(Which::All, Ended::Quitting).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires the pinned programs in TICKETD_BROWSER_USE_PROGRAMS; run explicitly with --include-ignored"]
async fn a_new_driver_is_no_change_of_the_page() {
    let programs = programs();
    let desk = Desk::new(Some(programs)).await;
    let agent = Agent::new("chat", 1);
    desk.ask(&agent, desk.open("/issues/42")).await;
    lose_the_answers(&desk, false).await;
    let wait = BrowserAction::Wait {
        expect: None,
        seconds: 3,
    };
    let wait = desk.ask(&agent, wait).await;
    assert!(wait.text.contains("Nothing changed within 3 seconds"));
    // The old references are void, so the whole page is told again.
    assert!(wait.text.contains("button \"Save\" [e"));
    desk.jobs.end(Which::All, Ended::Quitting).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires the pinned programs in TICKETD_BROWSER_USE_PROGRAMS; run explicitly with --include-ignored"]
async fn a_control_that_the_driver_cannot_measure_is_not_called_gone() {
    let programs = programs();
    let desk = Desk::new(Some(programs)).await;
    desk.allowed
        .send_modify(|allowed| allowed.sites[0].pictures = true);
    let agent = Agent::new("chat", 1);
    let open = desk.ask(&agent, desk.open("/issues/42")).await;
    let line = (open.text.lines())
        .find(|line| line.contains("button \"Save\""))
        .unwrap();
    let from = line.rfind('[').unwrap() + 1;
    let save = line[from..line.len() - 1].parse().unwrap();
    lose_the_answers(&desk, false).await;
    let picture = BrowserAction::Screenshot {
        part: Some(save),
        scale: 1,
    };
    assert_eq!(desk.ask(&agent, picture).await.code, Some("not_read"));
    let look = desk.ask(&agent, snapshot(None)).await;
    assert_eq!(look.code, None);
    desk.jobs.end(Which::All, Ended::Quitting).await;
}

#[cfg(windows)]
#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires the pinned programs in TICKETD_BROWSER_USE_PROGRAMS; run explicitly with --include-ignored"]
async fn a_browser_that_dies_while_a_wait_waits_for_its_page_is_no_answer() {
    let programs = programs();
    let desk = Desk::new(Some(programs)).await;
    let agent = Agent::new("chat", 1);
    desk.ask(&agent, desk.open("/issues/42")).await;
    let id = desk.see(|view| view.title == "Issue 42").await.id;
    desk.jobs.control(id, Control::TakeOver).await.unwrap();
    let wait = BrowserAction::Wait {
        expect: None,
        seconds: 15,
    };
    let dies = async {
        tokio::time::sleep(Duration::from_secs(1)).await;
        let ids = browser_processes(desk.folder.path());
        let mut system = System::new().unwrap();
        system.refresh_processes(ProcessesToUpdate::Some(&ids), true);
        for process in ids.iter().filter_map(|id| system.process(*id)) {
            process.kill();
        }
        Instant::now()
    };
    let (waited, killed) = tokio::join!(desk.ask(&agent, wait), dies);
    assert_eq!(waited.code, Some("browser_failed"));
    // Long before the wait would have ended by itself.
    assert!(killed.elapsed() < Duration::from_secs(5));
    assert_eq!(desk.stages(), [Stage::Ended(Ended::Failed)]);
    desk.jobs.end(Which::All, Ended::Quitting).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires the pinned programs in TICKETD_BROWSER_USE_PROGRAMS; run explicitly with --include-ignored"]
async fn a_driver_that_dies_ends_its_browser_without_a_step() {
    let programs = programs();
    let desk = Desk::new(Some(programs)).await;
    let agent = Agent::new("chat", 1);
    desk.ask(&agent, desk.open("/issues/42")).await;
    // Its background program, by the number it wrote down. No other process is touched.
    let written = std::fs::read_to_string(&driver_files(&desk, "pid")[0]).unwrap();
    let pid = Pid::from_u32(written.trim().parse().unwrap());
    let mut system = System::new().unwrap();
    system.refresh_processes(ProcessesToUpdate::Some(&[pid]), true);
    // This takes a while on Windows, where it starts a program. The other one is gone when it returns.
    assert!(system.process(pid).unwrap().kill());
    let started = Instant::now();
    desk.see(|view| view.stage == Stage::Ended(Ended::Failed))
        .await;
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "{:?}",
        started.elapsed()
    );
    // Waits until its programs have ended. Then its folder is gone too.
    desk.jobs.end(Which::All, Ended::Quitting).await;
    assert_eq!(desk.left(), 0);
    let told = desk.ask(&agent, snapshot(None)).await;
    assert_eq!(told.code, Some("browser_failed"));
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires the pinned programs in TICKETD_BROWSER_USE_PROGRAMS; run explicitly with --include-ignored"]
async fn what_the_page_told_a_person_is_not_told_to_the_agent() {
    let programs = programs();
    let desk = Desk::new(Some(programs)).await;
    let agent = Agent::new("chat", 1);
    desk.ask(&agent, desk.open("/private")).await;
    let id = desk.see(|view| view.title == "Private").await.id;
    desk.jobs.control(id, Control::TakeOver).await.unwrap();
    let mine = desk.see(|view| view.holder == Holder::Person).await;
    desk.click(id, mine.number, 0.5).unwrap();
    desk.see(|view| view.question.is_some()).await;
    desk.jobs.control(id, Control::Yes).await.unwrap();
    desk.see(|view| view.question.is_none()).await;
    // The request that the page tried with it has to arrive first.
    tokio::time::sleep(Duration::from_secs(1)).await;
    desk.jobs.control(id, Control::GiveBack).await.unwrap();
    let after = desk.ask(&agent, snapshot(None)).await;
    assert!(after.text.contains("button \"Show\""));
    assert!(!after.text.contains("4471"));
    assert!(!after.text.contains("private.example"));
    assert!(!after.text.contains("downloads nothing"));
    assert!(!after.text.contains("ticketd-private"));
    desk.jobs.end(Which::All, Ended::Quitting).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires the pinned programs in TICKETD_BROWSER_USE_PROGRAMS; run explicitly with --include-ignored"]
async fn a_new_title_is_shown_while_a_person_holds_the_page() {
    let programs = programs();
    let desk = Desk::new(Some(programs)).await;
    let agent = Agent::new("chat", 1);
    desk.ask(&agent, desk.open("/renamed")).await;
    let id = desk.jobs.browsers().borrow()[0].id;
    let _watching = desk.jobs.pictures(id).unwrap();
    desk.jobs.control(id, Control::TakeOver).await.unwrap();
    desk.see(|view| view.title == "After").await;
    let end = desk.jobs.end(Which::All, Ended::Quitting);
    tokio::pin!(end);
    // Polled once: the access is gone, the job is still being cleared away.
    tokio::select! {
        biased;
        () = &mut end => {}
        () = std::future::ready(()) => {}
    }
    // What the pointer sends then is late, not a failure to tell the person about.
    assert_eq!(desk.click(id, 2, 0.5).unwrap_err().code, "not_yours");
    end.await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires the pinned programs in TICKETD_BROWSER_USE_PROGRAMS; run explicitly with --include-ignored"]
async fn a_title_made_of_an_address_keeps_its_secret() {
    let programs = programs();
    let desk = Desk::new(Some(programs)).await;
    let agent = Agent::new("chat", 1);
    let open = desk
        .ask(&agent, desk.open("/reset?token=made-up-token"))
        .await;
    assert!(open.text.contains("/reset?token=[hidden] \""));
    assert!(!open.text.contains("made-up-token"));
    let view = desk.see(|view| view.title.contains("/reset")).await;
    assert!(!view.title.contains("made-up-token"), "{}", view.title);
    desk.jobs.end(Which::All, Ended::Quitting).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires the pinned programs in TICKETD_BROWSER_USE_PROGRAMS; run explicitly with --include-ignored"]
async fn a_page_cannot_keep_ticketd_busy_with_its_secrets() {
    let programs = programs();
    let desk = Desk::new(Some(programs)).await;
    let agent = Agent::new("chat", 1);
    let long = desk.ask(&agent, desk.open("/endless?200000")).await;
    assert!(long.text.contains("heading \"Endless\""));
    // More than ticketd looks for, so nothing of it is shown.
    let too_long = desk.ask(&agent, desk.open("/endless?300000")).await;
    assert_eq!(too_long.code, Some("held_back"));
    assert!(!too_long.text.contains("Endless"));
    let stop = desk.jobs.control(desk.views()[0].id, Control::Stop);
    let stopped = tokio::time::timeout(HANGS, stop).await;
    stopped.unwrap().unwrap();
    assert_eq!(desk.left(), 0);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires the pinned programs in TICKETD_BROWSER_USE_PROGRAMS; run explicitly with --include-ignored"]
async fn a_pictures_answer_keeps_the_secret_of_its_address() {
    let programs = programs();
    let desk = Desk::new(Some(programs)).await;
    desk.allowed
        .send_modify(|allowed| allowed.sites[0].pictures = true);
    let agent = Agent::new("chat", 1);
    desk.ask(&agent, desk.open("/reset-password/made-up-reset-7"))
        .await;
    let picture = BrowserAction::Screenshot {
        part: None,
        scale: 1,
    };
    let picture = desk.ask(&agent, picture).await;
    assert_eq!(picture.code, None, "{}", picture.text);
    assert!(picture.text.contains("/reset-password/[hidden]"));
    assert!(!picture.text.contains("made-up-reset-7"));
    desk.jobs.end(Which::All, Ended::Quitting).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires the pinned programs in TICKETD_BROWSER_USE_PROGRAMS; run explicitly with --include-ignored"]
async fn a_browser_ends_with_its_turn_and_its_text_with_it() {
    let programs = programs();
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
    tokio::time::timeout(HANGS, ended).await.unwrap().unwrap();

    // The next Turn of the same Chat learns what happened, and nothing of the page.
    let next = Agent::new("chat", 2);
    let earlier = desk.ask(&next, BrowserAction::Result { id }).await;
    assert!(earlier.text.contains("Build 82"));
    assert!(!earlier.text.contains("Issue 42"));
    assert!(earlier.text.contains("its browser went with it"));
    let another = Agent::new("another chat", 1);
    let refused = desk.ask(&another, BrowserAction::Result { id }).await;
    assert_eq!(refused.code, Some("unknown_request"));
    desk.jobs.end(Which::All, Ended::Quitting).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires the pinned programs in TICKETD_BROWSER_USE_PROGRAMS; run explicitly with --include-ignored"]
async fn a_person_takes_over_and_only_their_hand_back_lets_the_agent_in() {
    let programs = programs();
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
        first = tokio::time::timeout(HANGS, pictures.next())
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
    // This site's ticketd file names no record. A person's save still goes out, for the site to refuse.
    assert!(!mine.read_only);
    // A wait that is over while the person still has the page did not fail.
    let wait = BrowserAction::Wait {
        expect: None,
        seconds: 1,
    };
    let waited = desk.ask(&agent, wait).await;
    assert_eq!(waited.code, None);
    assert!(waited.text.contains("taken over"));
    // Words that were never seen are no success.
    let wait = BrowserAction::Wait {
        expect: Some("Saved".to_owned()),
        seconds: 1,
    };
    assert_eq!(desk.ask(&agent, wait).await.code, Some("taken_over"));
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
#[ignore = "requires the pinned programs in TICKETD_BROWSER_USE_PROGRAMS; run explicitly with --include-ignored"]
async fn taking_a_site_back_closes_its_browser() {
    let programs = programs();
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
#[ignore = "requires the pinned programs in TICKETD_BROWSER_USE_PROGRAMS; run explicitly with --include-ignored"]
async fn a_locked_computer_has_no_browser() {
    let programs = programs();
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
    for address in ["https://example.com/", "file:///C:/", "http://192.168.0.1/"] {
        let answer = desk.ask(&agent, open(address)).await;
        assert_eq!(answer.code, Some("not_allowed"), "{address}");
    }
    // Nobody is asked for what couldn't be opened anyway.
    let answer = desk.ask(&agent, open("http://localhost:1/")).await;
    assert_eq!(answer.code, Some("no_programs"));
    assert_eq!(agent.questions(), 0);
    // Allowed, but the pinned programs aren't there. No other browser is used instead.
    let answer = desk.ask(&agent, desk.open("/issues/42")).await;
    assert_eq!(answer.code, Some("no_programs"));
    desk.allowed.send_modify(|allowed| allowed.on = false);
    let answer = desk.ask(&agent, desk.open("/issues/42")).await;
    assert_eq!(answer.code, Some("off"));
    assert_eq!(desk.left(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn while_the_browser_is_not_there_nobody_is_asked_and_nothing_opens() {
    // Nothing can be written below a file, so this fetch fails before it asks anybody for anything.
    let file = tempfile::NamedTempFile::new().unwrap();
    let install = Install::new(&file.path().join("browser"));
    let launcher = env!("CARGO_BIN_EXE_ticketd-browser-launcher").into();
    let desk = Desk::launching(Some(Source::Install(install.clone())), launcher).await;
    let agent = Agent::new("chat", 1).will_hear(Verdict::Always);
    let elsewhere = BrowserAction::Open {
        address: "http://localhost:1/".to_owned(),
        purpose: "Look".to_owned(),
        record: None,
        confirm: false,
    };
    let mut state = install.state();

    for said in ["hasn't fetched its browser", "no working browser"] {
        for action in [desk.open("/issues/42"), elsewhere.clone()] {
            let answer = desk.ask(&agent, action).await;
            assert_eq!(answer.code, Some("no_programs"));
            assert!(answer.text.contains(said), "{}", answer.text);
        }
        let status = desk.ask(&agent, BrowserAction::Status).await;
        assert!(status.text.contains(said), "{}", status.text);
        install.fetch();
        let failed = |state: &InstallState| matches!(state, InstallState::Failed { .. });
        state.wait_for(failed).await.unwrap();
    }
    assert_eq!(agent.questions(), 0);
    assert!(desk.jobs.browsers().borrow().is_empty());
    assert_eq!(desk.left(), 0);
}

/// Files where the programs belong. Enough for everything that starts no browser.
fn no_browser() -> tempfile::TempDir {
    let folder = tempfile::tempdir().unwrap();
    for name in [
        "agent-browser/agent-browser.exe",
        "chrome-headless-shell-win64/chrome-headless-shell.exe",
    ] {
        let path = folder.path().join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "").unwrap();
    }
    folder
}

#[tokio::test(flavor = "multi_thread")]
async fn only_what_could_be_opened_is_asked_about_and_a_no_holds_for_the_turn() {
    let programs = no_browser();
    let desk = Desk::new(Some(programs.path().to_owned())).await;
    desk.disallow();
    let agent = Agent::new("chat", 1).will_hear(Verdict::No);

    let nothing = BrowserAction::Open {
        address: "http://localhost:1/".to_owned(),
        purpose: "Look".to_owned(),
        record: None,
        confirm: false,
    };
    assert_eq!(desk.ask(&agent, nothing).await.code, Some("no_site"));
    desk.allowed.send_modify(|allowed| allowed.on = false);
    let off = desk.ask(&agent, desk.open("/issues/42")).await;
    assert_eq!(off.code, Some("off"));
    desk.allowed.send_modify(|allowed| allowed.on = true);
    assert_eq!(agent.questions(), 0);

    for _ in 0..2 {
        let no = desk.ask(&agent, desk.open("/issues/42")).await;
        assert_eq!(no.code, Some("not_allowed"));
        assert!(no.text.contains("said no"));
    }
    assert_eq!(agent.questions(), 1);

    // Nor is anybody asked while the computer is locked.
    desk.locked.store(true, Ordering::Relaxed);
    let agent = Agent::new("chat", 2);
    let locked = desk.ask(&agent, desk.open("/issues/42")).await;
    assert_eq!((locked.code, agent.questions()), (Some("stopped"), 0));
    assert_eq!(desk.left(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_open_question_is_asked_once_and_goes_away_with_the_right() {
    let programs = no_browser();
    let desk = Desk::new(Some(programs.path().to_owned())).await;
    desk.disallow();
    type End = fn(&Desk, &Agent);
    let ends: [(&str, End); 3] = [
        ("turn_over", |_, agent| {
            agent.turn.send_replace(false);
        }),
        ("off", |desk, _| {
            desk.allowed.send_modify(|allowed| allowed.on = false);
        }),
        // Last, because the computer stays locked.
        ("stopped", |desk, _| {
            desk.locked.store(true, Ordering::Relaxed)
        }),
    ];
    for (turn, (code, end)) in (1..).zip(ends) {
        desk.allowed.send_modify(|allowed| allowed.on = true);
        let agent = Agent::new("chat", turn);
        let (first, second, ()) = tokio::join!(
            desk.ask(&agent, desk.open("/issues/42")),
            desk.ask(&agent, desk.open("/touch")),
            async {
                while agent.questions() == 0 {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
                assert_eq!(agent.questions(), 1);
                end(&desk, &agent);
                // Too late.
                agent
                    .answers
                    .send_modify(|answers| answers.push(Verdict::ThisTask { pictures: false }));
            }
        );
        assert_eq!([first.code, second.code], [Some(code); 2]);
        assert_eq!(agent.questions(), 1);
    }
    assert_eq!(desk.left(), 0);
    assert!(desk.views().is_empty());
}

#[tokio::test(start_paused = true)]
async fn an_agent_that_waited_long_enough_hears_how_to_read_the_answer() {
    let programs = no_browser();
    let desk = Desk::new(Some(programs.path().to_owned())).await;
    desk.disallow();
    let agent = Agent::new("chat", 1);
    let id = Uuid::new_v4();
    let waited = desk
        .jobs
        .answer(agent.clone(), id, desk.open("/issues/42"))
        .await;
    assert_eq!(waited.code, Some("asked"));
    assert!(
        waited
            .text
            .contains(&format!("ticketd browser result {id}"))
    );
    agent
        .answers
        .send_modify(|answers| answers.push(Verdict::No));
    let read = desk.ask(&agent, BrowserAction::Result { id }).await;
    assert_eq!(read.code, Some("not_allowed"));
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires the pinned programs in TICKETD_BROWSER_USE_PROGRAMS; run explicitly with --include-ignored"]
async fn a_yes_for_one_task_counts_for_its_turn_and_site_alone() {
    let programs = programs();
    let desk = Desk::new(Some(programs)).await;
    desk.disallow();
    let agent = Agent::new("chat", 1).will_hear(Verdict::ThisTask { pictures: false });
    let open = desk.ask(&agent, desk.open("/issues/42")).await;
    assert_eq!(open.code, None);
    // Somebody else's site doesn't close it.
    desk.allow("http://localhost:1");
    desk.ask(&agent, BrowserAction::Close).await;
    assert_eq!(desk.ask(&agent, desk.open("/touch")).await.code, None);
    assert_eq!(agent.questions(), 1);

    // A hand back takes the open browser into the next Turn without a new question.
    let id = desk.see(|view| view.title == "Touch").await.id;
    desk.jobs.control(id, Control::Pause).await.unwrap();
    agent.turn.send_replace(false);
    let message = desk.jobs.control(id, Control::GiveBack).await.unwrap();
    let mut next = Agent::new("chat", 2);
    next.who.message = message;
    assert_eq!(desk.ask(&next, desk.open("/touch")).await.code, None);
    assert_eq!(next.questions(), 0);

    // Another Turn is asked again.
    next.turn.send_replace(false);
    desk.see(|view| view.stage == Stage::Ended(Ended::TurnOver))
        .await;
    let later = Agent::new("chat", 3).will_hear(Verdict::No);
    let refused = desk.ask(&later, desk.open("/touch")).await;
    assert_eq!(refused.code, Some("not_allowed"));
    assert_eq!(later.questions(), 1);
    desk.jobs.end(Which::All, Ended::Quitting).await;
    assert_eq!(desk.left(), 0);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires the pinned programs in TICKETD_BROWSER_USE_PROGRAMS; run explicitly with --include-ignored"]
async fn always_needs_the_site_among_the_allowed_and_off_closes_one_task() {
    let programs = programs();
    let desk = Desk::new(Some(programs)).await;
    desk.disallow();
    // A yes for always that was not saved opens nothing.
    let agent = Agent::new("chat", 1).will_hear(Verdict::Always);
    let unsaved = desk.ask(&agent, desk.open("/issues/42")).await;
    assert_eq!(unsaved.code, Some("not_allowed"));
    let agent = Agent::new("chat", 2).will_hear(Verdict::ThisTask { pictures: false });
    assert_eq!(desk.ask(&agent, desk.open("/issues/42")).await.code, None);
    desk.allowed.send_modify(|allowed| allowed.on = false);
    desk.see(|view| view.stage == Stage::Ended(Ended::NotAllowed))
        .await;
    desk.jobs.end(Which::All, Ended::Quitting).await;
    assert_eq!(desk.left(), 0);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires the pinned programs in TICKETD_BROWSER_USE_PROGRAMS; run explicitly with --include-ignored"]
async fn a_page_on_its_way_lands_under_a_person_only_if_there_was_none() {
    let programs = programs();
    for (before, path, lands) in [
        (Some("/touch"), "/slow", false),
        // These come from an empty page, and the person would be left with that.
        (Some("/touch"), "/slow#part", true),
        (None, "/slow", true),
    ] {
        let desk = Desk::new(Some(programs.clone())).await;
        let agent = Agent::new("chat", 1);
        if let Some(before) = before {
            desk.ask(&agent, desk.open(before)).await;
        }
        let take_over = async {
            while !(desk.site.asked.lock().unwrap().iter()).any(|line| line.contains("/slow")) {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
            let id = desk.views().pop().unwrap().id;
            desk.jobs.control(id, Control::TakeOver).await.unwrap();
            id
        };
        let (answer, id) = tokio::join!(desk.ask(&agent, desk.open(path)), take_over);
        assert_eq!(answer.code, Some("taken_over"));
        // Longer than the server takes.
        tokio::time::sleep(Duration::from_secs(4)).await;
        let view = desk.views().pop().unwrap();
        assert_eq!(view.address.ends_with("/touch"), !lands, "{}", view.address);
        // In a fresh browser Chromium names the address also when nothing came.
        desk.jobs.control(id, Control::GiveBack).await.unwrap();
        let look = desk.ask(&agent, snapshot(None)).await.text;
        assert_eq!(look.contains("Too late"), lands, "{look}");
        desk.jobs.end(Which::All, Ended::Quitting).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires the pinned programs in TICKETD_BROWSER_USE_PROGRAMS; run explicitly with --include-ignored"]
async fn a_worker_that_starts_between_two_steps_runs() {
    let programs = programs();
    let desk = Desk::new(Some(programs)).await;
    let agent = Agent::new("chat", 1);
    desk.ask(&agent, desk.open("/worker")).await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    let wait = BrowserAction::Wait {
        expect: Some("Worker answered".to_owned()),
        seconds: 5,
    };
    assert_eq!(desk.ask(&agent, wait).await.code, None);
    desk.jobs.end(Which::All, Ended::Quitting).await;
}

/// On one thread, so that the step can't run between the pause and the resume.
#[tokio::test]
#[ignore = "requires the pinned programs in TICKETD_BROWSER_USE_PROGRAMS; run explicitly with --include-ignored"]
async fn a_pause_that_is_taken_back_at_once_still_stops_the_step() {
    let programs = programs();
    let desk = Desk::new(Some(programs)).await;
    let agent = Agent::new("chat", 1);
    desk.ask(&agent, desk.open("/touch")).await;
    let wait = BrowserAction::Wait {
        expect: Some("never".to_owned()),
        seconds: 8,
    };
    let pause = async {
        let id = desk.see(|view| view.doing.is_some()).await.id;
        tokio::time::sleep(Duration::from_millis(500)).await;
        desk.jobs.control(id, Control::Pause).await.unwrap();
        desk.jobs.control(id, Control::GiveBack).await.unwrap();
    };
    let (answer, ()) = tokio::join!(desk.ask(&agent, wait), pause);
    assert_eq!(answer.code, Some("paused"));
    assert_eq!(desk.ask(&agent, snapshot(None)).await.code, None);
    assert_eq!(desk.stages(), [Stage::Open]);
    desk.jobs.end(Which::All, Ended::Quitting).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires the pinned programs in TICKETD_BROWSER_USE_PROGRAMS; run explicitly with --include-ignored"]
async fn a_pause_outlasts_the_command_that_it_ended() {
    let programs = programs();
    let desk = Desk::new(Some(programs)).await;
    let agent = Agent::new("chat", 1);
    desk.ask(&agent, desk.open("/touch")).await;
    let wait = BrowserAction::Wait {
        expect: Some("never".to_owned()),
        seconds: 8,
    };
    let pause = async {
        let id = desk.see(|view| view.doing.is_some()).await.id;
        desk.jobs.control(id, Control::Pause).await.unwrap();
        id
    };
    let (ended, id) = tokio::join!(desk.ask(&agent, wait), pause);
    assert!(ended.text.contains("paused"), "{}", ended.text);
    tokio::time::sleep(Duration::from_secs(3)).await;
    let view = desk.views().pop().unwrap();
    assert_eq!((view.stage, view.holder), (Stage::Open, Holder::Nobody));
    assert_eq!(view.title, "Touch");

    desk.jobs.control(id, Control::GiveBack).await.unwrap();
    let read = desk.ask(&agent, snapshot(None)).await;
    assert!(read.text.contains("textbox \"Name\""));
    desk.jobs.end(Which::All, Ended::Quitting).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires the pinned programs in TICKETD_BROWSER_USE_PROGRAMS; run explicitly with --include-ignored"]
async fn a_paused_browser_leaves_the_other_one_working() {
    let programs = programs();
    let desk = Desk::new(Some(programs)).await;
    let first = Agent::new("first", 1);
    let second = Agent::new("second", 1);
    desk.ask(&first, desk.open("/touch")).await;
    let paused = desk.see(|view| view.title == "Touch").await.id;
    desk.jobs.control(paused, Control::Pause).await.unwrap();

    let open = desk.ask(&second, desk.open("/ticking")).await;
    assert_eq!(open.code, None);
    // Once more, now that there is another one.
    desk.jobs.control(paused, Control::GiveBack).await.unwrap();
    desk.jobs.control(paused, Control::Pause).await.unwrap();
    assert_eq!(desk.ask(&second, snapshot(None)).await.code, None);
    let wait = BrowserAction::Wait {
        expect: None,
        seconds: 5,
    };
    let waited = desk.ask(&second, wait).await;
    assert_eq!(waited.code, None);
    assert!(waited.text.contains("The page changed"), "{}", waited.text);
    let id = desk.see(|view| view.chat == "second").await.id;
    changes(&mut desk.jobs.pictures(id).unwrap()).await;
    desk.jobs.end(Which::All, Ended::Quitting).await;
}

/// Stops the browser and counts what the site is asked from 100 ms after the call on.
async fn stop_and_listen(desk: &Desk, id: Uuid) {
    let called = tokio::time::Instant::now();
    let asked = || desk.site.asked.lock().unwrap().len();
    let soon = async {
        tokio::time::sleep_until(called + Duration::from_millis(100)).await;
        asked()
    };
    let (stopped, then) = tokio::join!(desk.jobs.control(id, Control::Stop), soon);
    stopped.unwrap();
    tokio::time::sleep(Duration::from_secs(1)).await;
    let asked = desk.site.asked.lock().unwrap().clone();
    assert_eq!(asked.len(), then, "{:?}", &asked[then..]);
}

/// Until the site was asked for this often.
async fn asked_for(desk: &Desk, path: &str, times: usize) {
    let start = Instant::now();
    while (desk.site.asked.lock().unwrap().iter())
        .filter(|line| line.contains(path))
        .count()
        < times
    {
        assert!(start.elapsed() < HANGS, "{path} was not asked for");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

/// Nothing of the page, neither for the command that ran nor for a later one.
async fn nothing_is_told(desk: &Desk, agent: &Agent, running: Answer) {
    let later = desk.ask(agent, snapshot(None)).await;
    for answer in [running, later] {
        assert_eq!(answer.code, Some("stopped"));
        assert!(!answer.text.contains("heading"), "{}", answer.text);
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires the pinned programs in TICKETD_BROWSER_USE_PROGRAMS; run explicitly with --include-ignored"]
async fn after_stop_the_site_gets_nothing_more() {
    // A page that asks all the time, also while its next address hangs, and while the driver hangs.
    for hangs in ["page", "driver"] {
        let programs = programs();
        let desk = Desk::new(Some(programs)).await;
        let agent = Agent::new("chat", 1);
        assert_eq!(desk.ask(&agent, desk.open("/polling")).await.code, None);
        let id = desk.see(|view| view.title == "Polling").await.id;
        let running = if hangs == "page" {
            desk.open("/never")
        } else {
            for port in driver_files(&desk, "port") {
                let relay = TcpListener::bind("127.0.0.1:0").await.unwrap();
                std::fs::write(&port, relay.local_addr().unwrap().port().to_string()).unwrap();
                tokio::spawn(async move {
                    let mut held = Vec::new();
                    while let Ok((stream, _)) = relay.accept().await {
                        held.push(stream);
                    }
                });
            }
            snapshot(None)
        };
        let stop = async {
            desk.see(|view| view.doing.is_some()).await;
            let beats = (desk.site.asked.lock().unwrap().iter())
                .filter(|line| line.contains("/beat"))
                .count();
            asked_for(&desk, "/beat", beats + 20).await;
            stop_and_listen(&desk, id).await;
        };
        let (running, ()) = tokio::join!(desk.ask(&agent, running), stop);
        nothing_is_told(&desk, &agent, running).await;
    }

    // A page that would save 200 ms from now.
    let programs = programs();
    let desk = Desk::new(Some(programs)).await;
    desk.allowed
        .send_modify(|allowed| allowed.sites[0].throwaway = true);
    let agent = Agent::new("chat", 1);
    let stop = async {
        let id = desk.see(|view| view.live).await.id;
        asked_for(&desk, "/armed", 1).await;
        stop_and_listen(&desk, id).await;
    };
    let (running, ()) = tokio::join!(desk.ask(&agent, desk.open("/saving")), stop);
    let asked = desk.site.asked.lock().unwrap().clone();
    assert!(
        !asked.iter().any(|line| line.starts_with("POST")),
        "{asked:?}"
    );
    nothing_is_told(&desk, &agent, running).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires the pinned programs in TICKETD_BROWSER_USE_PROGRAMS; run explicitly with --include-ignored"]
async fn the_window_gets_no_way_into_the_browser_and_an_unchanged_page_stays_live() {
    let programs = programs();
    let desk = Desk::new(Some(programs)).await;
    let agent = Agent::new("chat", 1);
    desk.ask(&agent, desk.open("/touch")).await;
    let view = desk.see(|view| view.title == "Touch").await;
    let mut pictures = desk.jobs.pictures(view.id).unwrap();
    let picture = loop {
        let next = tokio::time::timeout(HANGS, pictures.next()).await;
        if let Some(picture) = next.unwrap().unwrap() {
            break picture;
        }
    };
    // Only a number and a JPEG. A new field doesn't compile here until somebody has looked at it.
    let ticketd_browser_use::Picture { number: _, jpeg } = &*picture;
    assert!(jpeg.starts_with("/9j/"));

    let json = serde_json::to_value(&view).unwrap();
    let mut fields: Vec<&str> = (json.as_object().unwrap().keys())
        .map(String::as_str)
        .collect();
    fields.sort_unstable();
    assert_eq!(
        fields,
        [
            "address",
            "agent",
            "build",
            "chat",
            "closes_at",
            "doing",
            "holder",
            "id",
            "live",
            "number",
            "purpose",
            "question",
            "read_only",
            "record",
            "returning",
            "stage",
            "title",
        ]
    );
    let text = json.to_string();
    let job = std::fs::read_dir(desk.folder.path()).unwrap().next();
    let job = job.unwrap().unwrap().file_name().into_string().unwrap();
    let mut hidden = vec![job, "ws://".to_owned(), "devtools".to_owned()];
    for file in driver_files(&desk, "port") {
        hidden.push(file.file_stem().unwrap().to_str().unwrap().to_owned());
        hidden.push(std::fs::read_to_string(&file).unwrap().trim().to_owned());
    }
    assert_eq!(hidden.len(), 5, "{hidden:?}");
    for word in hidden {
        assert!(!text.contains(&word), "{word} in {text}");
    }

    // Longer than the two seconds between two looks and the four that an answer may take, twice.
    let mut views = desk.jobs.browsers();
    let lost = views.wait_for(|views| views.iter().any(|view| !view.live));
    let lost = tokio::time::timeout(Duration::from_secs(13), lost).await;
    assert!(lost.is_err(), "the picture was called lost");
    desk.jobs.end(Which::All, Ended::Quitting).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires the pinned programs in TICKETD_BROWSER_USE_PROGRAMS; run explicitly with --include-ignored"]
async fn two_chats_get_only_what_is_their_own() {
    let programs = programs();
    let desk = Desk::new(Some(programs)).await;
    desk.allowed
        .send_modify(|allowed| allowed.sites[0].pictures = true);
    let chats = [
        ("first", "Issue 42", "/issues/42"),
        ("second", "Issue 43", "/issues/43"),
    ];
    let mut opened = Vec::new();
    for (chat, title, path) in chats {
        let agent = Agent::new(chat, 1);
        let receipt = Uuid::new_v4();
        let open = (desk.jobs.answer(agent.clone(), receipt, desk.open(path))).await;
        assert!(open.text.contains(title), "{}", open.text);
        opened.push((agent, receipt, open));
    }
    let mut files = Vec::new();
    for (index, (chat, title, path)) in chats.into_iter().enumerate() {
        let (agent, receipt, open) = &opened[index];
        let (other_agent, other_receipt, _) = &opened[1 - index];
        let other_title = chats[1 - index].1;
        assert!(!open.text.contains(other_title));
        let read = desk
            .ask(agent, BrowserAction::Result { id: *receipt })
            .await;
        assert_eq!(read, *open);
        let refused = desk
            .ask(agent, BrowserAction::Result { id: *other_receipt })
            .await;
        assert_eq!(refused.code, Some("unknown_request"));
        assert_ne!(agent.who.chat, other_agent.who.chat);
        let view = desk.views().into_iter().find(|view| view.chat == chat);
        let view = view.unwrap();
        assert_eq!(view.title, title);
        assert!(view.address.ends_with(path), "{}", view.address);
        let picture = BrowserAction::Screenshot {
            part: None,
            scale: 1,
        };
        let picture = desk.ask(agent, picture).await;
        let page = picture.text;
        assert!(
            page.contains(title) && !page.contains(other_title),
            "{page}"
        );
        files.push(PathBuf::from(page.split_once("File: ").unwrap().1.trim()));
    }
    assert_ne!(files[0], files[1]);
    assert_ne!(
        std::fs::read(&files[0]).unwrap(),
        std::fs::read(&files[1]).unwrap()
    );

    let (first, ..) = &opened[0];
    let (second, ..) = &opened[1];
    let id = desk.views().into_iter().find(|view| view.chat == "second");
    desk.jobs
        .control(id.unwrap().id, Control::Stop)
        .await
        .unwrap();
    assert!(
        desk.ask(first, snapshot(None))
            .await
            .text
            .contains("Issue 42")
    );
    assert!(files[0].exists() && !files[1].exists());

    let third = Agent::new("third", 1);
    assert_eq!(desk.ask(&third, desk.open("/issues/43")).await.code, None);
    assert_eq!(desk.ask(&third, BrowserAction::Close).await.code, None);
    assert!(
        desk.ask(first, snapshot(None))
            .await
            .text
            .contains("Issue 42")
    );
    assert_eq!(desk.ask(second, snapshot(None)).await.code, Some("stopped"));
    desk.jobs.end(Which::All, Ended::Quitting).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires the pinned programs in TICKETD_BROWSER_USE_PROGRAMS; run explicitly with --include-ignored"]
async fn a_slow_viewer_gets_the_newest_picture_and_none_of_the_old_ones() {
    let programs = programs();
    let desk = Desk::new(Some(programs)).await;
    let agent = Agent::new("chat", 1);
    desk.ask(&agent, desk.open("/ticking")).await;
    let id = desk.see(|view| view.title == "Ticking").await.id;
    let mut pictures = desk.jobs.pictures(id).unwrap();
    let mut next = async || loop {
        let next = tokio::time::timeout(HANGS, pictures.next()).await;
        if let Some(picture) = next.unwrap().unwrap() {
            break picture.number;
        }
    };
    let first = next().await;
    // The page changes five times a second.
    tokio::time::sleep(Duration::from_secs(2)).await;
    let newest = next().await;
    assert!(newest > first + 3, "{first} {newest}");
    desk.jobs.end(Which::All, Ended::Quitting).await;
}

/// The wait for the page counts, so that one `wait` never takes twice as long.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires the pinned programs in TICKETD_BROWSER_USE_PROGRAMS; run explicitly with --include-ignored"]
async fn a_wait_that_gets_the_page_back_ends_when_it_would_have() {
    let programs = programs();
    let desk = Desk::new(Some(programs)).await;
    let agent = Agent::new("chat", 1);
    desk.ask(&agent, desk.open("/touch")).await;
    let id = desk.see(|view| view.title == "Touch").await.id;
    desk.jobs.control(id, Control::TakeOver).await.unwrap();
    let wait = BrowserAction::Wait {
        expect: Some("never".to_owned()),
        seconds: 8,
    };
    let back = async {
        tokio::time::sleep(Duration::from_secs(6)).await;
        desk.jobs.control(id, Control::GiveBack).await.unwrap();
    };
    let started = Instant::now();
    let (waited, ()) = tokio::join!(desk.ask(&agent, wait), back);
    assert_eq!(waited.code, Some("not_there"));
    let took = started.elapsed();
    assert!(took < Duration::from_secs(12), "{took:?}");
    desk.jobs.end(Which::All, Ended::Quitting).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires the pinned programs in TICKETD_BROWSER_USE_PROGRAMS; run explicitly with --include-ignored"]
async fn a_person_reads_that_nothing_can_be_saved_where_the_site_has_no_ticketd_file() {
    let programs = programs();
    let desk = Desk::new(Some(programs)).await;
    desk.site.bare.store(true, Ordering::Relaxed);
    let agent = Agent::new("chat", 1);
    desk.ask(&agent, desk.open("/touch")).await;
    let id = desk.see(|view| view.title == "Touch").await.id;
    desk.jobs.control(id, Control::TakeOver).await.unwrap();
    desk.see(|view| view.holder == Holder::Person && view.read_only)
        .await;
    desk.jobs.end(Which::All, Ended::Quitting).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires the pinned programs in TICKETD_BROWSER_USE_PROGRAMS; run explicitly with --include-ignored"]
async fn an_agent_hears_why_a_page_that_loads_with_post_stays_empty() {
    let programs = programs();
    let desk = Desk::new(Some(programs)).await;
    desk.site.bare.store(true, Ordering::Relaxed);
    let agent = Agent::new("chat", 1);
    desk.ask(&agent, desk.open("/query#4000")).await;
    let id = desk.see(|view| view.title == "Query").await.id;
    desk.jobs.control(id, Control::TakeOver).await.unwrap();
    tokio::time::sleep(Duration::from_secs(5)).await;
    desk.jobs.control(id, Control::GiveBack).await.unwrap();
    // Only that there was something: what the page did for a person stays theirs.
    let back = desk.ask(&agent, snapshot(None)).await.text;
    assert!(back.contains("held back something"), "{back}");
    assert!(!back.contains("graphql"), "{back}");

    // Each time the page loads, because each time its data is missing.
    for _ in 0..2 {
        let open = desk.ask(&agent, desk.open("/query")).await;
        let wait = BrowserAction::Wait {
            expect: Some("No data".to_owned()),
            seconds: 5,
        };
        let waited = desk.ask(&agent, wait).await;
        assert_eq!(waited.code, None);
        let told = [open.text, waited.text].concat();
        assert!(
            told.contains(r#"wanted to change or send: "POST /graphql"."#),
            "{told}"
        );
    }
    desk.jobs.end(Which::All, Ended::Quitting).await;
}

/// The launcher here is none, so starting a browser would be told as a failure. This shows that no start
/// is tried after a Stop. A Stop during the start itself is covered by `engine.rs`.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires the pinned programs in TICKETD_BROWSER_USE_PROGRAMS; run explicitly with --include-ignored"]
async fn a_stop_before_the_browser_runs_starts_none() {
    let programs = programs();
    let desk = Desk::launching(Some(Source::Folder(programs)), "no-launcher-here".into()).await;
    desk.site.slow.store(true, Ordering::Relaxed);
    let agent = Agent::new("chat", 1);
    let stop = async {
        let id = desk.see(|view| view.stage == Stage::Opening).await.id;
        tokio::time::sleep(Duration::from_millis(300)).await;
        desk.jobs.control(id, Control::Stop).await.unwrap();
    };
    let (answer, ()) = tokio::join!(desk.ask(&agent, desk.open("/touch")), stop);
    assert_eq!(answer.code, Some("stopped"));
    assert_eq!(desk.left(), 0);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires the pinned programs in TICKETD_BROWSER_USE_PROGRAMS; run explicitly with --include-ignored"]
async fn what_a_person_holds_stays_theirs() {
    let programs = programs();
    let desk = Desk::new(Some(programs)).await;
    let agent = Agent::new("chat", 1);
    let first = Uuid::new_v4();
    desk.jobs
        .answer(agent.clone(), first, desk.open("/issues/42"))
        .await;
    let status = desk.ask(&agent, BrowserAction::Status).await;
    assert!(status.text.contains("/issues/42"));
    let id = desk.see(|view| view.title == "Issue 42").await.id;
    desk.jobs.control(id, Control::TakeOver).await.unwrap();

    // Neither closing nor opening another site takes the page from the person.
    let other = Site::start().await;
    desk.allow(&other.origin);
    let elsewhere = BrowserAction::Open {
        address: other.origin.clone(),
        purpose: "Read another site".to_owned(),
        record: None,
        confirm: false,
    };
    for asked in [BrowserAction::Close, elsewhere] {
        assert_eq!(desk.ask(&agent, asked).await.code, Some("taken_over"));
    }
    assert_eq!(desk.stages(), [Stage::Open]);

    // Nothing says where the person is, or what was on the page, also after the hand back.
    for _ in 0..2 {
        let status = desk.ask(&agent, BrowserAction::Status).await;
        let result = desk.ask(&agent, BrowserAction::Result { id: first }).await;
        // What was read before the hold is answered like a command that came during it, also later.
        assert_eq!(result.code, Some("taken_over"));
        assert!(!result.text.contains("Issue 42"));
        if desk.views()[0].holder == Holder::Person {
            assert!(!status.text.contains("/issues/42"));
            assert!(status.text.contains("taken over"));
            desk.jobs.control(id, Control::GiveBack).await.unwrap();
        }
    }

    // A later Turn hears nothing of where an earlier one's page is.
    desk.jobs.control(id, Control::Pause).await.unwrap();
    agent.turn.send_replace(false);
    let next = Agent::new("chat", 2);
    let status = desk.ask(&next, BrowserAction::Status).await;
    assert!(!status.text.contains("/issues/42"));
    desk.jobs.end(Which::All, Ended::Quitting).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires the pinned programs in TICKETD_BROWSER_USE_PROGRAMS; run explicitly with --include-ignored"]
async fn a_stop_counts_for_the_turn_that_waited_for_the_page() {
    let programs = programs();
    let desk = Desk::new(Some(programs)).await;
    let agent = Agent::new("chat", 1);
    desk.ask(&agent, desk.open("/touch")).await;
    let id = desk.see(|view| view.title == "Touch").await.id;
    desk.jobs.control(id, Control::TakeOver).await.unwrap();
    agent.turn.send_replace(false);
    let next = Agent::new("chat", 2);
    assert_eq!(desk.ask(&next, snapshot(None)).await.code, Some("held"));
    desk.jobs.control(id, Control::Stop).await.unwrap();
    let again = desk.ask(&next, desk.open("/touch")).await;
    assert_eq!(again.code, Some("stopped"));
    assert_eq!(desk.left(), 0);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires the pinned programs in TICKETD_BROWSER_USE_PROGRAMS; run explicitly with --include-ignored"]
async fn a_third_browser_waits_for_a_place_and_says_until_when() {
    let programs = programs();
    let desk = Desk::new(Some(programs)).await;
    let other = Site::start().await;
    desk.allow(&other.origin);
    let first = Agent::new("first", 1);
    let second = Agent::new("second", 1);
    desk.ask(&first, desk.open("/touch")).await;
    desk.ask(&second, desk.open("/touch")).await;
    let open = BrowserAction::Open {
        address: format!("{}/touch", other.origin),
        purpose: "Wait for a place".to_owned(),
        record: None,
        confirm: false,
    };
    // A third one that waits, until `end` ends the wait.
    let waits = async |chat: &str, end: &dyn Fn(&Agent, Uuid)| {
        let agent = Agent::new(chat, 1);
        let wait = desk.ask(&agent, open.clone());
        let end = async {
            let view = desk
                .see(|view| view.chat == chat && view.stage == Stage::Queued)
                .await;
            let left = view.closes_at.unwrap() - now();
            assert!((20_000..=30_000).contains(&left), "{left}");
            end(&agent, view.id);
        };
        let both = async { tokio::join!(wait, end).0 };
        tokio::time::timeout(HANGS, both).await.unwrap().code
    };

    // Paused too: a Turn that ends gives up its place, there is no page to keep.
    assert_eq!(
        waits("over", &|agent, id| {
            let paused = desk.jobs.control(id, Control::Pause);
            assert_eq!(
                futures_util::FutureExt::now_or_never(paused),
                Some(Ok(None))
            );
            agent.turn.send_replace(false);
        })
        .await,
        Some("turn_over")
    );
    assert_eq!(
        waits("stopped", &|_, id| {
            // Stop takes the access away when first polled. Nobody waits for the rest here.
            let _ = futures_util::FutureExt::now_or_never(desk.jobs.control(id, Control::Stop));
        })
        .await,
        Some("stopped")
    );
    assert_eq!(
        waits("taken back", &|_, _| {
            desk.allowed.send_modify(|allowed| {
                allowed.sites.pop();
            });
        })
        .await,
        Some("not_allowed")
    );
    desk.allow(&other.origin);

    // None of them keeps its turn in the line: the next one gets the place that is freed.
    let third = Agent::new("third", 1);
    let close = async {
        desk.see(|view| view.chat == "third" && view.stage == Stage::Queued)
            .await;
        desk.ask(&first, BrowserAction::Close).await
    };
    let (opened, _) = tokio::join!(desk.ask(&third, open.clone()), close);
    assert_eq!(opened.code, None);
    let view = desk.see(|view| view.chat == "third").await;
    assert_eq!((view.stage, view.closes_at), (Stage::Open, None));

    let fourth = Agent::new("fourth", 1);
    let id = Uuid::new_v4();
    let began = std::time::Instant::now();
    let answer = desk.jobs.answer(fourth.clone(), id, open.clone()).await;
    assert_eq!(answer.code, Some("no_place"));
    assert!(began.elapsed() >= Duration::from_secs(30));
    let again = desk.ask(&fourth, BrowserAction::Result { id }).await;
    assert_eq!(again, answer);
    desk.jobs.end(Which::All, Ended::Quitting).await;
}

/// On one thread, so that the test hears of the step's end before the answer is stored.
#[tokio::test]
#[ignore = "requires the pinned programs in TICKETD_BROWSER_USE_PROGRAMS; run explicitly with --include-ignored"]
async fn text_read_just_before_a_takeover_is_not_told() {
    let programs = programs();
    let desk = Arc::new(Desk::new(Some(programs)).await);
    let agent = Agent::new("chat", 1);
    desk.ask(&agent, desk.open("/touch")).await;
    let take_over = tokio::spawn({
        let desk = Arc::clone(&desk);
        let mut views = desk.jobs.browsers();
        async move {
            let id = {
                let busy = views.wait_for(|views| views[0].doing.is_some()).await;
                busy.unwrap()[0].id
            };
            views
                .wait_for(|views| views[0].doing.is_none())
                .await
                .unwrap();
            desk.jobs.control(id, Control::TakeOver).await.unwrap();
        }
    });
    let id = Uuid::new_v4();
    let answer = desk.jobs.answer(agent.clone(), id, snapshot(None)).await;
    take_over.await.unwrap();
    assert!(!answer.text.contains("textbox"), "{}", answer.text);
    assert_eq!(answer.code, Some("taken_over"));
    let later = desk.ask(&agent, BrowserAction::Result { id }).await;
    assert!(!later.text.contains("textbox"));
    assert_eq!(later.code, Some("taken_over"));
    // An answer that was stored long before says the same.
    let browser = desk.views()[0].id;
    desk.jobs.control(browser, Control::GiveBack).await.unwrap();
    let id = Uuid::new_v4();
    let read = desk.jobs.answer(agent.clone(), id, snapshot(None)).await;
    assert!(read.text.contains("textbox"));
    desk.jobs.control(browser, Control::Pause).await.unwrap();
    let later = desk.ask(&agent, BrowserAction::Result { id }).await;
    assert_eq!(later.code, Some("paused"));
    desk.jobs.end(Which::All, Ended::Quitting).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires the pinned programs in TICKETD_BROWSER_USE_PROGRAMS; run explicitly with --include-ignored"]
async fn a_secret_in_the_address_is_hidden_like_one_on_the_page() {
    let programs = programs();
    let desk = Desk::new(Some(programs)).await;
    let agent = Agent::new("chat", 1);
    let open = desk
        .ask(&agent, desk.open("/reset-password/made-up-reset-7"))
        .await;
    assert!(open.text.contains("/reset-password/[hidden]"));
    assert!(!open.text.contains("made-up-reset-7"));
    let status = desk.ask(&agent, BrowserAction::Status).await;
    assert!(!status.text.contains("made-up-reset-7"), "{}", status.text);
    // What the page changes by itself keeps it hidden too.
    let view = desk.see(|view| view.address.ends_with("#again")).await;
    assert!(
        !view.address.contains("made-up-reset-7"),
        "{}",
        view.address
    );
    desk.jobs.end(Which::All, Ended::Quitting).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires the pinned programs in TICKETD_BROWSER_USE_PROGRAMS; run explicitly with --include-ignored"]
async fn a_stop_counts_for_the_turn_that_only_asked_for_the_status() {
    let programs = programs();
    let desk = Desk::new(Some(programs)).await;
    let agent = Agent::new("chat", 1);
    desk.ask(&agent, desk.open("/touch")).await;
    let id = desk.see(|view| view.title == "Touch").await.id;
    desk.jobs.control(id, Control::TakeOver).await.unwrap();
    agent.turn.send_replace(false);
    let next = Agent::new("chat", 2);
    desk.ask(&next, BrowserAction::Status).await;
    desk.jobs.control(id, Control::Stop).await.unwrap();
    let again = desk.ask(&next, desk.open("/touch")).await;
    assert_eq!(again.code, Some("stopped"));
    assert_eq!(desk.left(), 0);
}

#[tokio::test(start_paused = true)]
async fn a_yes_after_the_command_heard_asked_opens_nothing_and_is_kept() {
    let programs = no_browser();
    let desk = Desk::new(Some(programs.path().to_owned())).await;
    desk.disallow();
    let agent = Agent::new("chat", 1);
    let id = Uuid::new_v4();
    let waited = desk
        .jobs
        .answer(agent.clone(), id, desk.open("/issues/42"))
        .await;
    assert_eq!(waited.code, Some("asked"));
    agent
        .answers
        .send_modify(|answers| answers.push(Verdict::ThisTask { pictures: false }));
    let read = desk.ask(&agent, BrowserAction::Result { id }).await;
    assert_eq!(read.code, Some("allowed"));
    assert!(read.text.contains("Open the page again"));
    assert!(desk.views().is_empty());
    // Nobody is asked again, and this time it opens: only the programs here are none.
    let again = desk.ask(&agent, desk.open("/issues/42")).await;
    assert_eq!((again.code, agent.questions()), (Some("no_programs"), 1));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_question_ends_when_the_site_is_allowed_elsewhere() {
    let programs = no_browser();
    let desk = Desk::new(Some(programs.path().to_owned())).await;
    desk.disallow();
    let first = Agent::new("first", 1);
    let second = Agent::new("second", 1);
    let always = async {
        while first.questions() + second.questions() < 2 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        desk.allow(&desk.site.origin);
        first
            .answers
            .send_modify(|answers| answers.push(Verdict::Always));
    };
    let both = async {
        tokio::join!(
            desk.ask(&first, desk.open("/touch")),
            desk.ask(&second, desk.open("/touch")),
            always
        )
    };
    let (first, second, ()) = tokio::time::timeout(HANGS, both)
        .await
        .expect("the second question stayed open");
    // Both went on to open. Only the programs here are none.
    assert_eq!([first.code, second.code], [Some("no_programs"); 2]);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires the pinned programs in TICKETD_BROWSER_USE_PROGRAMS; run explicitly with --include-ignored"]
async fn a_question_ends_when_the_person_stops_the_browser_opened_meanwhile() {
    let programs = programs();
    let desk = Desk::new(Some(programs)).await;
    let other = Site::start().await;
    let agent = Agent::new("chat", 1);
    let elsewhere = BrowserAction::Open {
        address: other.origin.clone(),
        purpose: "Read another site".to_owned(),
        record: None,
        confirm: false,
    };
    let stop = async {
        while agent.questions() == 0 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        desk.ask(&agent, desk.open("/touch")).await;
        let id = desk.see(|view| view.title == "Touch").await.id;
        desk.jobs.control(id, Control::Stop).await.unwrap();
    };
    let both = async { tokio::join!(desk.ask(&agent, elsewhere), stop).0 };
    let asked = tokio::time::timeout(HANGS, both)
        .await
        .expect("the question stayed open");
    assert_eq!(asked.code, Some("stopped"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_yes_for_one_task_does_not_survive_off_and_on() {
    let programs = no_browser();
    let desk = Desk::new(Some(programs.path().to_owned())).await;
    desk.disallow();
    let agent = Agent::new("chat", 1).will_hear(Verdict::ThisTask { pictures: false });
    let allowed = desk.allowed.clone();
    // After the yes and before the browser opens.
    *agent.after_answer.lock().unwrap() = Some(Box::new(move || {
        // A thread of its own, so that ticketd's workers hear of it while this one waits.
        let turned = std::thread::spawn(move || {
            allowed.send_modify(|allowed| allowed.on = false);
            std::thread::sleep(Duration::from_millis(200));
            allowed.send_modify(|allowed| allowed.on = true);
        });
        turned.join().unwrap();
    }));
    let answer = desk.ask(&agent, desk.open("/issues/42")).await;
    assert_eq!(answer.code, Some("not_allowed"));
    assert!(desk.views().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires the pinned programs in TICKETD_BROWSER_USE_PROGRAMS; run explicitly with --include-ignored"]
async fn a_page_that_keeps_asking_is_told_of_the_first_twenty() {
    let programs = programs();
    let desk = Desk::new(Some(programs)).await;
    let agent = Agent::new("chat", 1);
    let open = desk.ask(&agent, desk.open("/alerts")).await;
    assert!(open.text.contains("\"Notice 19\""));
    assert!(!open.text.contains("\"Notice 20\""));
    assert!(open.text.contains("10 more"));
    desk.jobs.end(Which::All, Ended::Quitting).await;
}

/// The time as the window knows it.
fn now() -> i64 {
    let since = std::time::UNIX_EPOCH.elapsed().unwrap();
    since.as_millis().try_into().unwrap()
}

/// The pinned pair copied into `to`, for a test that damages it.
fn copy_pair(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let to = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_pair(&entry.path(), &to);
        } else {
            std::fs::copy(entry.path(), to).unwrap();
        }
    }
}

fn copy_programs(to: &Path) {
    let from = programs();
    for part in ["agent-browser", "chrome-headless-shell-win64"] {
        copy_pair(&from.join(part), &to.join(part));
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires the pinned programs in TICKETD_BROWSER_USE_PROGRAMS; run explicitly with --include-ignored"]
async fn a_pair_that_changes_under_an_open_browser_starts_nothing_more() {
    let copy = tempfile::tempdir().unwrap();
    copy_programs(copy.path());
    let desk = Desk::new(Some(copy.path().to_owned())).await;
    let agent = Agent::new("chat", 1);
    assert_eq!(desk.ask(&agent, desk.open("/touch")).await.code, None);

    // Windows lets a running program be renamed. The open page is still told of.
    let browser = copy
        .path()
        .join("chrome-headless-shell-win64/chrome-headless-shell.exe");
    std::fs::rename(&browser, browser.with_extension("old")).unwrap();
    let status = desk.ask(&agent, BrowserAction::Status).await;
    assert!(status.text.contains("Yours shows"), "{}", status.text);
    std::fs::rename(browser.with_extension("old"), &browser).unwrap();

    // No library by its name: a driver that started anyway would try to load it.
    std::fs::write(copy.path().join("agent-browser/planted.txt"), "planted").unwrap();
    let look = desk.ask(&agent, snapshot(None)).await;
    assert_eq!(look.code, Some("no_programs"));
    assert!(look.text.contains("not the expected build"));
    assert_eq!(desk.stages(), [Stage::Ended(Ended::Failed)]);
    desk.jobs.end(Which::All, Ended::Quitting).await;
    assert_eq!(desk.left(), 0);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires the pinned programs in TICKETD_BROWSER_USE_PROGRAMS; run explicitly with --include-ignored"]
async fn a_damaged_pair_ends_every_browser_before_it_is_replaced() {
    // The name of the pair's folder, asked where nothing is looked for.
    let nowhere = tempfile::tempdir().unwrap();
    let folder = Install::new(&nowhere.path().join("none")).folder();
    let root = tempfile::tempdir().unwrap();
    let pair = root.path().join(folder.file_name().unwrap());
    copy_programs(&pair);
    let install = Install::new(root.path());
    let ready = |state: &InstallState| *state == InstallState::Ready;
    install.state().wait_for(ready).await.unwrap();
    let launcher = env!("CARGO_BIN_EXE_ticketd-browser-launcher").into();
    let desk = Desk::launching(Some(Source::Install(install)), launcher).await;
    let agent = Agent::new("chat", 1);
    assert_eq!(desk.ask(&agent, desk.open("/touch")).await.code, None);
    let id = desk.views()[0].id;
    desk.jobs.control(id, Control::TakeOver).await.unwrap();
    desk.jobs.end_if_damaged().await;
    assert_eq!(desk.stages(), [Stage::Open]);

    std::fs::write(pair.join("agent-browser/planted.txt"), "planted").unwrap();
    let other = Agent::new("another chat", 1);
    let refused = desk.ask(&other, desk.open("/touch")).await;
    assert_eq!(refused.code, Some("no_programs"));
    desk.jobs.end_if_damaged().await;
    assert!(desk.stages().contains(&Stage::Ended(Ended::Failed)));
    assert!(!desk.stages().contains(&Stage::Open));
    std::fs::remove_dir_all(&pair).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires the pinned programs in TICKETD_BROWSER_USE_PROGRAMS; run explicitly with --include-ignored"]
async fn status_names_only_an_address_that_was_looked_at() {
    let programs = programs();
    let desk = Desk::new(Some(programs)).await;
    let agent = Agent::new("chat", 1);
    let never = desk.ask(&agent, desk.open("/never")).await;
    assert_eq!(never.code, Some("loading"));
    let status = desk.ask(&agent, BrowserAction::Status).await;
    let site = format!("Yours shows {}.", desk.site.origin);
    assert!(status.text.contains(&site), "{}", status.text);

    desk.ask(&agent, desk.open("/moves")).await;
    desk.see(|view| view.address.contains("/moved/")).await;
    let status = desk.ask(&agent, BrowserAction::Status).await;
    assert!(status.text.contains("/moves."), "{}", status.text);
    assert!(!status.text.contains("made-up-later-9"));
    desk.jobs.end(Which::All, Ended::Quitting).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires the pinned programs in TICKETD_BROWSER_USE_PROGRAMS; run explicitly with --include-ignored"]
async fn a_reference_from_before_a_hand_back_is_refused_as_old() {
    let programs = programs();
    let desk = Desk::new(Some(programs)).await;
    let agent = Agent::new("chat", 1);
    let mut look = desk.ask(&agent, desk.open("/touch")).await;
    let id = desk.see(|view| view.title == "Touch").await.id;
    for hold in [Control::TakeOver, Control::Pause] {
        let part = BrowserAction::Snapshot {
            part: Some(reference(&look.text, "textbox \"Name\"")),
            find: None,
        };
        assert_eq!(desk.ask(&agent, part.clone()).await.code, None);

        desk.jobs.control(id, hold).await.unwrap();
        desk.jobs.control(id, Control::GiveBack).await.unwrap();
        let old = desk.ask(&agent, part).await;
        assert_eq!(old.code, Some("old_reference"));
        assert!(!old.text.contains("textbox"));
        assert!(!old.text.contains("button"));
        look = desk.ask(&agent, snapshot(None)).await;
    }
    desk.jobs.end(Which::All, Ended::Quitting).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires the pinned programs in TICKETD_BROWSER_USE_PROGRAMS; run explicitly with --include-ignored"]
async fn a_site_taken_back_while_its_page_is_held_leaves_the_agent_nothing() {
    let programs = programs();
    let desk = Desk::new(Some(programs)).await;
    for (chat, hold) in [("paused", Control::Pause), ("taken", Control::TakeOver)] {
        let agent = Agent::new(chat, 1);
        desk.ask(&agent, desk.open("/issues/42")).await;
        let id = desk.see(|view| view.title == "Issue 42").await.id;
        desk.jobs.control(id, hold).await.unwrap();
        desk.disallow();
        desk.see(|view| view.stage == Stage::Ended(Ended::NotAllowed))
            .await;
        assert!(desk.jobs.control(id, Control::GiveBack).await.is_err());
        let after = desk.ask(&agent, snapshot(None)).await;
        assert_eq!(after.code, Some("not_allowed"));
        assert!(!after.text.contains("Issue 42"));
        assert!(!after.text.contains("textbox"));
        desk.allow(&desk.site.origin);
    }
    desk.jobs.end(Which::All, Ended::Quitting).await;
    assert_eq!(desk.left(), 0);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires the pinned programs in TICKETD_BROWSER_USE_PROGRAMS; run explicitly with --include-ignored"]
async fn a_stop_while_the_page_does_not_answer_ends_the_command_and_takes_its_text() {
    let programs = programs();
    let desk = Desk::new(Some(programs)).await;
    let agent = Agent::new("chat", 1);
    let first = Uuid::new_v4();
    let look = desk
        .jobs
        .answer(agent.clone(), first, desk.open("/issues/42"))
        .await;
    assert!(look.text.contains("textbox"));
    let id = desk.see(|view| view.title == "Issue 42").await.id;
    let stop = async {
        while !(desk.site.asked.lock().unwrap().iter()).any(|line| line.contains("/never")) {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        desk.jobs.control(id, Control::Stop).await.unwrap();
        assert_eq!(desk.stages(), [Stage::Ended(Ended::Stopped)]);
    };
    let (running, ()) = tokio::join!(desk.ask(&agent, desk.open("/never")), stop);
    assert_eq!(running.code, Some("stopped"));
    let receipt = desk.ask(&agent, BrowserAction::Result { id: first }).await;
    assert!(receipt.text.contains("Build 82"));
    assert!(!receipt.text.contains("Issue 42"));
    assert!(!receipt.text.contains("textbox"));
    desk.jobs.end(Which::All, Ended::Quitting).await;
}

/// Until the picture has changed twice.
async fn changes(pictures: &mut Pictures) {
    let mut seen = Vec::new();
    while seen.len() < 3 {
        let next = tokio::time::timeout(HANGS, pictures.next()).await;
        if let Some(picture) = next.unwrap().unwrap()
            && seen.last() != Some(&picture.jpeg)
        {
            seen.push(picture.jpeg.clone());
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires the pinned programs in TICKETD_BROWSER_USE_PROGRAMS; run explicitly with --include-ignored"]
async fn one_browser_that_hangs_or_is_paused_leaves_the_other_alone() {
    let programs = programs();
    let desk = Desk::new(Some(programs)).await;
    let first = Agent::new("first", 1);
    let second = Agent::new("second", 1);
    desk.ask(&first, desk.open("/issues/42")).await;
    // Stands before the first driver, before there is a second one, and never answers.
    let port = driver_files(&desk, "port").remove(0);
    let relay = TcpListener::bind("127.0.0.1:0").await.unwrap();
    std::fs::write(&port, relay.local_addr().unwrap().port().to_string()).unwrap();
    let asked = Arc::new(tokio::sync::Notify::new());
    let heard = Arc::clone(&asked);
    tokio::spawn(async move {
        let mut held = Vec::new();
        while let Ok((stream, _)) = relay.accept().await {
            held.push(stream);
            heard.notify_one();
        }
    });
    let other = async {
        asked.notified().await;
        let open = desk.ask(&second, desk.open("/ticking")).await;
        assert_eq!(open.code, None);
        assert_eq!(desk.ask(&second, snapshot(None)).await.code, None);
        let id = desk.see(|view| view.chat == "second").await.id;
        let mut pictures = desk.jobs.pictures(id).unwrap();
        changes(&mut pictures).await;
        // Paused, its page still changes by itself, and the person still sees it.
        desk.jobs.control(id, Control::Pause).await.unwrap();
        changes(&mut pictures).await;
    };
    // Loading has the longest deadline of all steps.
    tokio::select! {
        biased;
        () = other => {}
        hung = desk.ask(&first, desk.open("/touch")) => panic!("the first one answered: {hung:?}"),
    }
    desk.jobs.end(Which::All, Ended::Quitting).await;
    assert_eq!(desk.left(), 0);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires the pinned programs in TICKETD_BROWSER_USE_PROGRAMS; run explicitly with --include-ignored"]
async fn no_answer_passes_16_kib() {
    let programs = programs();
    let desk = Desk::new(Some(programs)).await;
    let agent = Agent::new("chat", 1);
    let words = "z".repeat(20_000);
    for action in [
        desk.open("/long"),
        snapshot(None),
        snapshot(Some("long")),
        snapshot(Some(&words)),
        BrowserAction::Wait {
            expect: Some(words.clone()),
            seconds: 1,
        },
    ] {
        let answer = desk.ask(&agent, action).await;
        assert!(answer.text.len() <= 16 * 1024, "{}", answer.text.len());
        // Cut, and still a look at the page: a refusal would be short too.
        assert!(answer.text.contains("Look "), "{}", answer.text);
        assert!(answer.text.contains("/long"), "{}", answer.text);
    }
    desk.jobs.end(Which::All, Ended::Quitting).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_yes_for_one_task_is_gone_after_a_restart() {
    let programs = no_browser();
    let mut desk = Desk::new(Some(programs.path().to_owned())).await;
    desk.disallow();
    let agent = Agent::new("chat", 1)
        .will_hear(Verdict::ThisTask { pictures: false })
        .will_hear(Verdict::No);
    for _ in 0..2 {
        desk.ask(&agent, desk.open("/issues/42")).await;
    }
    assert_eq!(agent.questions(), 1);

    desk.jobs.end(Which::All, Ended::Quitting).await;
    desk.jobs = BrowserJobs::start(Setup {
        programs: Some(Source::Folder(programs.path().to_owned())),
        launcher: env!("CARGO_BIN_EXE_ticketd-browser-launcher").into(),
        folder: desk.folder.path().to_owned(),
        allowed: desk.allowed.subscribe(),
        never: None,
        is_locked: Box::new(|| false),
    });
    let again = desk.ask(&agent, desk.open("/issues/42")).await;
    assert_eq!((again.code, agent.questions()), (Some("not_allowed"), 2));
}

/// The longest wait and a longer one are one request, so the limit holds from where a request comes in.
#[tokio::test]
async fn a_wait_takes_15_seconds_at_most_whatever_the_command_says() {
    let desk = Desk::new(None).await;
    let agent = Agent::new("chat", 1);
    let id = Uuid::new_v4();
    let wait = |seconds| BrowserAction::Wait {
        expect: None,
        seconds,
    };
    let ask = async |seconds| desk.jobs.answer(agent.clone(), id, wait(seconds)).await;
    let longer = ask(u8::MAX).await;
    assert_eq!(longer.code, Some("no_browser"));
    assert_eq!(ask(LONGEST_WAIT_SECONDS).await, longer);
    assert_eq!(
        ask(LONGEST_WAIT_SECONDS - 1).await.code,
        Some("other_request")
    );
}

/// A desk with one open page and one picture of it, which the person allowed.
async fn pictured() -> (Desk, Agent, PathBuf) {
    let desk = Desk::new(Some(programs())).await;
    desk.allowed
        .send_modify(|allowed| allowed.sites[0].pictures = true);
    let agent = Agent::new("chat", 1);
    assert_eq!(desk.ask(&agent, desk.open("/issues/42")).await.code, None);
    let shot = desk.ask(&agent, PICTURE).await;
    assert_eq!(shot.code, None);
    let file = shot.text.split("File: ").nth(1).unwrap().trim().into();
    (desk, agent, file)
}

const PICTURE: BrowserAction = BrowserAction::Screenshot {
    part: None,
    scale: 1,
};

fn keep(pictures: &[u32]) -> BrowserAction {
    BrowserAction::Keep {
        pictures: pictures.to_vec(),
        on: KeepOn::Ticket("T-12".to_owned()),
        name: None,
    }
}

#[tokio::test]
#[ignore = "requires the pinned programs in TICKETD_BROWSER_USE_PROGRAMS; run explicitly with --include-ignored"]
async fn a_picture_becomes_a_file_only_on_a_yes_and_once_for_one_request() {
    let (desk, agent, _) = pictured().await;
    let unknown = desk.ask(&agent, keep(&[2])).await;
    assert_eq!(unknown.code, Some("no_picture"));
    assert_eq!(agent.questions(), 0);

    agent.keeps.send_replace(Some(true));
    let id = Uuid::new_v4();
    let first = desk.jobs.answer(agent.clone(), id, keep(&[1, 1])).await;
    assert_eq!(first.code, None, "{}", first.text);
    assert!(first.text.contains("file-1"));
    assert_eq!(
        desk.jobs.answer(agent.clone(), id, keep(&[1, 1])).await,
        first
    );
    assert_eq!(agent.questions(), 1);
    {
        let kept = agent.kept.lock().unwrap();
        assert_eq!(kept.len(), 1);
        assert!(kept[0].0.ends_with("picture 1.png"), "{}", kept[0].0);
    }

    // A no stays for the Turn, whatever else the agent then says about the picture.
    agent.keeps.send_replace(Some(false));
    assert_eq!(desk.ask(&agent, keep(&[1])).await.code, Some("not_kept"));
    agent.keeps.send_replace(Some(true));
    let other = BrowserAction::Keep {
        pictures: vec![1],
        on: KeepOn::Plan("a-plan".to_owned()),
        name: Some("Another name".to_owned()),
    };
    assert_eq!(desk.ask(&agent, other).await.code, Some("not_kept"));
    // It is a no to this one, not to the next.
    assert_eq!(desk.ask(&agent, PICTURE).await.code, None);
    let both = desk.ask(&agent, keep(&[1, 2])).await;
    assert_eq!(both.code, Some("not_kept"));
    assert!(both.text.contains("keep picture 1."), "{}", both.text);
    assert_eq!(agent.questions(), 2);
    assert_eq!(agent.kept.lock().unwrap().len(), 1);
    assert_eq!(desk.ask(&agent, keep(&[2])).await.code, None);
    assert_eq!(agent.questions(), 3);
}

/// An agent app can end the command before the person has answered.
#[tokio::test]
#[ignore = "requires the pinned programs in TICKETD_BROWSER_USE_PROGRAMS; run explicitly with --include-ignored"]
async fn asking_again_for_the_same_picture_is_the_same_question() {
    let (desk, agent, _) = pictured().await;
    let asked = || async {
        while agent.questions() == 0 {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    let again = Uuid::new_v4();
    let (first, second, ()) = tokio::join!(
        desk.ask(&agent, keep(&[1])),
        async {
            asked().await;
            desk.jobs.answer(agent.clone(), again, keep(&[1])).await
        },
        async {
            asked().await;
            tokio::time::sleep(Duration::from_millis(300)).await;
            agent.keeps.send_replace(Some(true));
        }
    );
    assert_eq!(first.code, None, "{}", first.text);
    assert_eq!(second, first);
    // Each of the two can read its answer.
    let result = desk.ask(&agent, BrowserAction::Result { id: again }).await;
    assert_eq!(result, first);
    assert_eq!(agent.questions(), 1);
    assert_eq!(agent.kept.lock().unwrap().len(), 1);
}

/// Every browser numbers its pictures from 1.
#[tokio::test]
#[ignore = "requires the pinned programs in TICKETD_BROWSER_USE_PROGRAMS; run explicitly with --include-ignored"]
async fn a_yes_for_one_browsers_picture_is_none_for_the_next_ones() {
    let (desk, agent, _) = pictured().await;
    let other = Site::start().await;
    desk.allow(&other.origin);
    desk.allowed
        .send_modify(|allowed| allowed.sites[1].pictures = true);
    agent.keeps.send_replace(Some(true));
    agent.stuck.store(true, Ordering::Relaxed);
    let asked = async |times| {
        let asked = async {
            while agent.questions() < times {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        };
        tokio::time::timeout(Duration::from_secs(20), asked).await
    };
    let (first, second, _) = tokio::join!(
        desk.ask(&agent, keep(&[1])),
        async {
            asked(1).await.unwrap();
            let open = BrowserAction::Open {
                address: format!("{}/issues/43", other.origin),
                purpose: "Read another issue".to_owned(),
                record: None,
                confirm: false,
            };
            assert_eq!(desk.ask(&agent, open).await.code, None);
            assert_eq!(desk.ask(&agent, PICTURE).await.code, None);
            desk.ask(&agent, keep(&[1])).await
        },
        async {
            let _ = asked(2).await;
            agent.stuck.store(false, Ordering::Relaxed);
        }
    );
    assert_eq!((first.code, second.code), (None, None));
    assert_ne!(first.text, second.text);
    assert_eq!(agent.questions(), 2);
    assert_eq!(agent.kept.lock().unwrap().len(), 2);
}

#[tokio::test]
#[ignore = "requires the pinned programs in TICKETD_BROWSER_USE_PROGRAMS; run explicitly with --include-ignored"]
async fn a_picture_that_was_changed_is_not_kept() {
    let (desk, agent, file) = pictured().await;
    std::fs::write(file, b"\x89PNG something else").unwrap();
    agent.keeps.send_replace(Some(true));
    assert_eq!(desk.ask(&agent, keep(&[1])).await.code, Some("changed"));
    assert_eq!(agent.questions(), 0);
    assert!(agent.kept.lock().unwrap().is_empty());
}

#[tokio::test]
#[ignore = "requires the pinned programs in TICKETD_BROWSER_USE_PROGRAMS; run explicitly with --include-ignored"]
async fn a_stop_or_a_pause_ends_the_question_and_nothing_is_kept() {
    for (control, code) in [(Control::Pause, "paused"), (Control::Stop, "stopped")] {
        let (desk, agent, _) = pictured().await;
        let id = desk.views()[0].id;
        let interrupt = async {
            while agent.questions() == 0 {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            // The person sees what they would keep, only while asked.
            let request = agent.keeping.lock().unwrap().unwrap();
            assert_eq!(desk.jobs.asked_pictures(request).len(), 1);
            desk.jobs.control(id, control).await.unwrap();
        };
        let (answer, ()) = tokio::join!(desk.ask(&agent, keep(&[1])), interrupt);
        assert_eq!(answer.code, Some(code));
        let request = agent.keeping.lock().unwrap().unwrap();
        assert!(desk.jobs.asked_pictures(request).is_empty());
        // A yes after it saves nothing.
        agent.keeps.send_replace(Some(true));
        assert!(agent.kept.lock().unwrap().is_empty());
    }
}

#[tokio::test]
#[ignore = "requires the pinned programs in TICKETD_BROWSER_USE_PROGRAMS; run explicitly with --include-ignored"]
async fn a_yes_after_the_command_heard_asked_still_keeps_the_picture_once() {
    let (desk, agent, _) = pictured().await;
    let id = Uuid::new_v4();
    // The command's patience passes at once. By hand, because a paused clock never moves by itself
    // while the pipe to the browser is being read.
    tokio::time::pause();
    let patience = async {
        while agent.questions() == 0 {
            tokio::task::yield_now().await;
        }
        tokio::time::advance(Duration::from_secs(91)).await;
    };
    let (asked, ()) = tokio::join!(desk.jobs.answer(agent.clone(), id, keep(&[1])), patience);
    tokio::time::resume();
    assert_eq!(asked.code, Some("asked"));
    assert!(agent.kept.lock().unwrap().is_empty());

    agent.keeps.send_replace(Some(true));
    let result = desk.ask(&agent, BrowserAction::Result { id }).await;
    assert_eq!(result.code, None, "{}", result.text);
    assert!(result.text.contains("file-1"), "{}", result.text);
    assert_eq!(agent.kept.lock().unwrap().len(), 1);
}
