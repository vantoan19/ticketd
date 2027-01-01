//! The engine with the real driver and the real browser. The tests are ignored: they need
//! `TICKETD_BROWSER_USE_PROGRAMS`, the folder with the programs. `TICKETD_BROWSER_USE_JOBS` says where
//! the job folders go.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
// The engine is private to the crate, and only a test in this folder gets the launcher. So it takes the
// engine in by its files. What it doesn't use of them isn't dead.
#![allow(dead_code)]

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::Duration,
};

use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::{TcpListener, TcpStream},
    task::AbortHandle,
    time::Instant,
};
use tokio_tungstenite::{
    WebSocketStream,
    tungstenite::{self, Message, client::IntoClientRequest},
};

#[path = "../src/browser.rs"]
mod browser;
#[path = "../src/driver.rs"]
mod driver;
#[path = "../src/folder.rs"]
mod folder;
#[path = "../src/gate.rs"]
mod gate;
#[path = "../src/launcher.rs"]
mod launcher;
#[path = "../src/line.rs"]
mod line;
#[path = "../src/programs.rs"]
mod programs;

use browser::Browser;
use driver::{AgentBrowser, Driver, DriverError, Step, StepReply};
use gate::Gate;
use programs::Programs;

const PAGE: &str = r#"<!doctype html><title>Issue 42</title><h1>Issue 42</h1>
<label>Title <input id=t value="Oak"></label>
<label>State <select id=s><option value=open>Open</option><option value=done>Done</option></select></label>
<button onclick="o.textContent='Saved '+t.value+' '+s.value">Save</button>
<p role=status id=o></p><iframe srcdoc="<button onclick=this.textContent='Pressed'>Inside</button>"></iframe><div style="height:3000px"></div><p>The end</p>"#;

/// The test's site is its proxy too: whatever the browser asks for, it gets the one page.
struct Site {
    port: u16,
    server: AbortHandle,
}

impl Drop for Site {
    fn drop(&mut self) {
        self.server.abort();
    }
}

impl Site {
    async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                tokio::spawn(async move {
                    let mut request = [0; 4096];
                    let size = stream.read(&mut request).await.unwrap_or(0);
                    if String::from_utf8_lossy(&request[..size]).contains("/slow/") {
                        tokio::time::sleep(Duration::from_secs(2)).await;
                    }
                    let answer = format!(
                        "HTTP/1.1 200 OK\r\ncontent-type: text/html\r\nconnection: close\r\ncontent-length: {}\r\n\r\n{PAGE}",
                        PAGE.len()
                    );
                    let _ = stream.write_all(answer.as_bytes()).await;
                });
            }
        })
        .abort_handle();
        Self { port, server }
    }

    fn url(&self) -> String {
        format!("http://127.0.0.1:{}/issues/42", self.port)
    }
}

struct Setup {
    programs: Programs,
    jobs: tempfile::TempDir,
    site: Site,
}

async fn setup() -> Setup {
    let folder = std::env::var_os("TICKETD_BROWSER_USE_PROGRAMS")
        .expect("TICKETD_BROWSER_USE_PROGRAMS names the folder with the programs");
    let programs = Programs::in_folder(Path::new(&folder)).unwrap();
    let jobs =
        std::env::var_os("TICKETD_BROWSER_USE_JOBS").map_or_else(std::env::temp_dir, PathBuf::from);
    std::fs::create_dir_all(&jobs).unwrap();
    Setup {
        programs,
        jobs: tempfile::Builder::new()
            .prefix("test-")
            .tempdir_in(jobs)
            .unwrap(),
        site: Site::start().await,
    }
}

struct Job {
    browser: Browser,
    gate: Gate,
    driver: AgentBrowser,
}

impl Setup {
    async fn browser(&self) -> Browser {
        Browser::start(
            &self.programs,
            Path::new(env!("CARGO_BIN_EXE_ticketd-browser-launcher")),
            self.jobs.path(),
            self.site.port,
            std::future::pending(),
        )
        .await
        .unwrap()
    }

    async fn driver(&self, browser: &Browser) -> (Gate, AgentBrowser) {
        let gate = Gate::new(browser.line()).await.unwrap();
        let driver = AgentBrowser::new(&self.programs, browser.folder(), gate.url()).unwrap();
        (gate, driver)
    }

    async fn job(&self) -> Job {
        let browser = self.browser().await;
        let (gate, driver) = self.driver(&browser).await;
        Job {
            browser,
            gate,
            driver,
        }
    }
}

fn steps(steps: &[&[&str]]) -> Vec<Step> {
    steps
        .iter()
        .map(|step| step.iter().map(|&word| word.to_owned()).collect())
        .collect()
}

fn soon() -> Instant {
    Instant::now() + Duration::from_secs(30)
}

/// Runs the steps with the gate open, and expects every one of them to work.
async fn run(job: &mut Job, what: &[&[&str]]) -> Vec<StepReply> {
    let _open = job.gate.open();
    let replies = job.driver.run(&steps(what), soon()).await.unwrap();
    for (reply, step) in replies.iter().zip(what) {
        assert!(reply.success, "{step:?}: {:?}", reply.error);
    }
    assert_eq!(replies.len(), what.len());
    replies
}

/// ticketd's own look at the page, past the gate.
async fn page(browser: &Browser, expression: &str) -> Value {
    let line = browser.line();
    let targets = line
        .call(None, "Target.getTargets", json!({}))
        .await
        .unwrap();
    let target = targets["targetInfos"]
        .as_array()
        .unwrap()
        .iter()
        .find(|target| target["type"] == "page")
        .unwrap();
    let attach = json!({"targetId": target["targetId"], "flatten": true});
    let session = line
        .call(None, "Target.attachToTarget", attach)
        .await
        .unwrap();
    let session = session["sessionId"].as_str().unwrap();
    let evaluate = json!({"expression": expression, "returnByValue": true});
    let result = line
        .call(Some(session), "Runtime.evaluate", evaluate)
        .await
        .unwrap();
    let detach = json!({"sessionId": session});
    line.call(None, "Target.detachFromTarget", detach)
        .await
        .unwrap();
    result["result"]["value"].clone()
}

fn system() -> System {
    let mut system = System::new().unwrap();
    system.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing()
            .with_cmd(UpdateKind::Always)
            .with_cwd(UpdateKind::Always),
    );
    system
}

/// The programs of a job: the browser names its folder on its command line, the driver works in it.
fn programs_of(folder: &Path) -> Vec<(Pid, String)> {
    let name = folder.file_name().unwrap().to_str().unwrap();
    system()
        .processes()
        .values()
        .filter(|process| process.thread_kind().is_none())
        .filter(|process| {
            process
                .cmd()
                .iter()
                .any(|word| word.to_string_lossy().contains(name))
                || process
                    .cwd()
                    .is_some_and(|cwd| cwd.to_string_lossy().contains(name))
        })
        .map(|process| (process.pid(), process.name().to_string_lossy().into_owned()))
        .collect()
}

fn listening(programs: &[(Pid, String)]) -> Vec<(String, u16)> {
    let pids: HashSet<u32> = programs.iter().map(|(pid, _)| pid.as_u32()).collect();
    listeners::get_all()
        .unwrap()
        .into_iter()
        .filter(|listener| {
            listener.state == listeners::SocketState::Listen && pids.contains(&listener.process.pid)
        })
        .map(|listener| (listener.process.name, listener.socket.port()))
        .collect()
}

async fn refused(port: u16) -> bool {
    !matches!(
        tokio::time::timeout(
            Duration::from_secs(3),
            TcpStream::connect(("127.0.0.1", port))
        )
        .await,
        Ok(Ok(_))
    )
}

/// Ends the job, and expects nothing of it to be left.
async fn end(mut job: Job) {
    let folder = job.browser.folder().to_owned();
    job.driver.end().await;
    drop(job.gate);
    assert!(job.browser.end().await);
    assert!(!folder.exists());
    assert_eq!(programs_of(&folder), []);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires the pinned programs in TICKETD_BROWSER_USE_PROGRAMS; run explicitly with --include-ignored"]
async fn a_job_opens_a_page_and_leaves_nothing_behind() {
    let setup = setup().await;
    // Somebody else's program. It runs until its input ends, however long the job takes.
    let mut other = Command::new("sort")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();

    let mut job = setup.job().await;
    let url = setup.site.url();
    let replies = run(&mut job, &[&["open", &url], &["snapshot", "-i"]]).await;
    let snapshot = replies[1].result["snapshot"].as_str().unwrap();
    assert!(snapshot.contains("Save"), "{snapshot}");

    let programs = programs_of(job.browser.folder());
    assert!(programs.iter().any(|(_, name)| name.contains("headless")));
    assert!(
        programs
            .iter()
            .any(|(_, name)| name.contains("agent-browser"))
    );
    // The browser has no port, and the driver only the one for its commands: its stream is off.
    let ports = listening(&programs);
    assert_eq!(ports.len(), 1, "{ports:?}");
    assert!(ports[0].0.contains("agent-browser"), "{ports:?}");
    let gate: u16 = job
        .gate
        .url()
        .split([':', '/'])
        .nth(4)
        .unwrap()
        .parse()
        .unwrap();

    end(job).await;
    assert!(refused(gate).await);
    assert!(refused(ports[0].1).await);
    assert_eq!(std::fs::read_dir(setup.jobs.path()).unwrap().count(), 0);
    assert!(other.try_wait().unwrap().is_none());
    other.kill().unwrap();
    other.wait().unwrap();
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires the pinned programs in TICKETD_BROWSER_USE_PROGRAMS; run explicitly with --include-ignored"]
async fn every_step_an_agent_has_works_through_the_gate() {
    let setup = setup().await;
    let mut job = setup.job().await;
    let url = setup.site.url();
    let replies = run(&mut job, &[&["open", &url], &["snapshot", "-i"]]).await;
    let refs = replies[1].result["refs"].as_object().unwrap().clone();
    let at = |role: &str| {
        let (name, _) = refs
            .iter()
            .find(|(_, found)| found["role"] == role && found["name"] != "Inside")
            .unwrap();
        format!("@{name}")
    };
    let (title, state, save) = (at("textbox"), at("combobox"), at("button"));
    let inside = refs
        .iter()
        .find(|(_, found)| found["name"] == "Inside")
        .map(|(name, _)| format!("@{name}"))
        .unwrap();

    run(
        &mut job,
        &[
            &["wait", &save],
            &["fill", &title, "Cedar"],
            &["select", &state, "done"],
            &["click", &save],
            &["wait", "--text", "Saved"],
            &["click", &inside],
            &["click", &title],
            &["press", "End"],
            &["press", "x"],
            &["press", "Tab"],
            &["scroll", "down", "600"],
            &["wait", "200"],
            &["snapshot"],
        ],
    )
    .await;

    let value = page(
        &job.browser,
        "[o.textContent, t.value, scrollY > 0, frames[0].document.body.innerText]",
    )
    .await;
    assert_eq!(
        value,
        json!(["Saved Cedar done", "Cedarx", true, "Pressed"])
    );
    run(
        &mut job,
        &[
            &["open", &format!("{url}?again")],
            &["wait", "--load", "networkidle"],
            &["wait", "--url", "**/issues/42?again"],
            &["click", "h1"],
            &["snapshot", "-i"],
        ],
    )
    .await;
    end(job).await;
}

/// What the gate answers to a connection attempt: the status that refused it, or none.
async fn knock(url: &str, origin: Option<&str>) -> Option<u16> {
    let mut request = url.into_client_request().unwrap();
    if let Some(origin) = origin {
        request
            .headers_mut()
            .insert("origin", origin.parse().unwrap());
    }
    let host = request.uri().authority().unwrap().as_str().to_owned();
    let stream = TcpStream::connect(host).await.unwrap();
    match tokio_tungstenite::client_async(request, stream).await {
        Ok(_) => None,
        Err(tungstenite::Error::Http(response)) => Some(response.status().as_u16()),
        Err(error) => panic!("{error}"),
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires the pinned programs in TICKETD_BROWSER_USE_PROGRAMS; run explicitly with --include-ignored"]
async fn a_gate_takes_one_connection_and_only_allowed_commands() {
    let setup = setup().await;
    let browser = setup.browser().await;
    let gate = Gate::new(browser.line()).await.unwrap();
    let url = gate.url();
    let (address, secret) = url.rsplit_once('/').unwrap();
    assert_eq!(secret.len(), 64);

    assert_eq!(knock(&format!("{address}/guess"), None).await, Some(403));
    assert_eq!(knock(&url, Some("http://evil.example")).await, Some(403));
    let mut stream = TcpStream::connect(address.trim_start_matches("ws://"))
        .await
        .unwrap();
    stream
        .write_all(b"GET /json/version HTTP/1.1\r\nhost: x\r\n\r\n")
        .await
        .unwrap();
    let mut status = String::new();
    BufReader::new(stream).read_line(&mut status).await.unwrap();
    assert!(status.starts_with("HTTP/1.1 403"), "{status}");

    let stream = TcpStream::connect(address.trim_start_matches("ws://"))
        .await
        .unwrap();
    let (mut socket, _) = tokio_tungstenite::client_async(url.as_str(), stream)
        .await
        .unwrap();
    assert_eq!(knock(&url, None).await, Some(403));

    let mut last = 0;
    let mut ask = async |method: &str, params: Value, session: Option<&str>| {
        last += 1;
        let mut command = json!({"id": last, "method": method, "params": params});
        if let Some(session) = session {
            command["sessionId"] = session.into();
        }
        socket
            .send(Message::text(command.to_string()))
            .await
            .unwrap();
        loop {
            let message = socket.next().await.unwrap().unwrap();
            let message: Value = serde_json::from_str(message.to_text().unwrap()).unwrap();
            if message["id"] == last {
                return message["error"]["message"].as_str().map(str::to_owned);
            }
        }
    };
    let closed = ask("Browser.getVersion", json!({}), None).await;
    assert!(closed.unwrap().contains("closed"));

    let open = gate.open();
    assert_eq!(ask("Browser.getVersion", json!({}), None).await, None);
    for (method, params) in [
        ("Browser.close", json!({})),
        ("Browser.setDownloadBehavior", json!({"behavior": "allow"})),
        ("Target.createBrowserContext", json!({})),
        ("Target.attachToBrowserTarget", json!({})),
        ("Target.sendMessageToTarget", json!({"message": "{}"})),
        ("Network.getCookies", json!({})),
        ("Fetch.enable", json!({})),
        (
            "Page.navigate",
            json!({"url": "file:///C:/Windows/win.ini"}),
        ),
        ("Page.navigate", json!({"url": "chrome://gpu"})),
        ("Target.createTarget", json!({"url": "about:blank"})),
    ] {
        let error = ask(method, params, None).await;
        assert!(
            error.is_some_and(|error| error.starts_with("ticketd refused")),
            "{method}"
        );
    }
    let foreign = ask("Browser.getVersion", json!({}), Some("0123")).await;
    // A frame that ended gets the same words. With others, the driver loses the answer it owes.
    assert_eq!(foreign.unwrap(), "Session with given id not found.");
    drop(open);
    assert!(ask("Browser.getVersion", json!({}), None).await.is_some());

    drop(socket);
    drop(gate);
    assert!(browser.end().await);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires the pinned programs in TICKETD_BROWSER_USE_PROGRAMS; run explicitly with --include-ignored"]
async fn closing_the_gate_stops_the_page_load_that_replaced_another() {
    let setup = setup().await;
    let browser = setup.browser().await;
    let gate = Gate::new(browser.line()).await.unwrap();
    let url = gate.url();
    let address = url.split('/').nth(2).unwrap();
    let stream = TcpStream::connect(address).await.unwrap();
    let (mut socket, _) = tokio_tungstenite::client_async(url.as_str(), stream)
        .await
        .unwrap();
    let _open = gate.open();
    let ask = |id: u64, method: &str, params: Value, session: &Value| {
        let mut command = json!({"id": id, "method": method, "params": params});
        if !session.is_null() {
            command["sessionId"] = session.clone();
        }
        Message::text(command.to_string())
    };
    let answer = async |socket: &mut WebSocketStream<TcpStream>, id: u64| loop {
        let message = socket.next().await.unwrap().unwrap();
        let mut message: Value = serde_json::from_str(message.to_text().unwrap()).unwrap();
        // The driver never hears of requests: a busy page would fill its buffer with them.
        let method = message["method"].as_str().unwrap_or_default();
        assert!(!method.starts_with("Network."), "{method}");
        if message["id"] == id {
            break message["result"].take();
        }
    };
    let root = Value::Null;
    socket
        .send(ask(1, "Target.getTargets", json!({}), &root))
        .await
        .unwrap();
    let targets = answer(&mut socket, 1).await;
    let target = targets["targetInfos"]
        .as_array()
        .unwrap()
        .iter()
        .find(|target| target["type"] == "page")
        .unwrap();
    let attach = json!({"targetId": target["targetId"], "flatten": true});
    socket
        .send(ask(2, "Target.attachToTarget", attach, &root))
        .await
        .unwrap();
    let session = answer(&mut socket, 2).await["sessionId"].take();

    socket
        .send(ask(5, "Network.enable", json!({}), &session))
        .await
        .unwrap();
    answer(&mut socket, 5).await;

    // The site takes two seconds for both. The second load replaces the first, which Chromium answers.
    for (id, path) in [(3, "/slow/a"), (4, "/slow/b")] {
        let address = json!({"url": format!("http://127.0.0.1:{}{path}", setup.site.port)});
        socket
            .send(ask(id, "Page.navigate", address, &session))
            .await
            .unwrap();
    }
    let replaced = answer(&mut socket, 3).await;
    assert_eq!(replaced["errorText"], "net::ERR_ABORTED", "{replaced}");

    // As a takeover does. The second page must not land under the person's hands.
    gate.close();
    tokio::time::sleep(Duration::from_secs(4)).await;
    assert_eq!(page(&browser, "location.href").await, json!("about:blank"));

    drop(socket);
    drop(gate);
    assert!(browser.end().await);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires the pinned programs in TICKETD_BROWSER_USE_PROGRAMS; run explicitly with --include-ignored"]
async fn with_the_gate_closed_the_driver_cannot_change_the_page() {
    let setup = setup().await;
    let mut job = setup.job().await;
    let url = setup.site.url();
    run(&mut job, &[&["open", &url]]).await;

    // The driver's own command port takes orders from any program. They end at the gate.
    let folder = job.browser.folder().to_owned();
    let port = std::fs::read_dir(&folder)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|path| {
            path.extension()
                .is_some_and(|extension| extension == "port")
        })
        .unwrap();
    let port: u16 = std::fs::read_to_string(port)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    let mut stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    let order = json!({"id": "x", "action": "evaluate", "script": "t.value='Taken'"});
    stream
        .write_all(format!("{order}\n").as_bytes())
        .await
        .unwrap();
    let mut answer = String::new();
    tokio::time::timeout(
        Duration::from_secs(30),
        BufReader::new(stream).read_line(&mut answer),
    )
    .await
    .unwrap()
    .unwrap();
    assert!(answer.contains("the gate is closed"), "{answer}");

    let refused = job
        .driver
        .run(&steps(&[&["fill", "#t", "Taken"]]), soon())
        .await
        .unwrap();
    assert!(!refused[0].success);
    assert_eq!(page(&job.browser, "t.value").await, json!("Oak"));
    end(job).await;
}

/// Whether a step failed, one way or the other.
fn failed(outcome: &Result<Vec<StepReply>, DriverError>) -> bool {
    outcome
        .as_ref()
        .map_or(true, |replies| replies.iter().any(|reply| !reply.success))
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires the pinned programs in TICKETD_BROWSER_USE_PROGRAMS; run explicitly with --include-ignored"]
async fn a_hung_driver_ends_at_the_deadline() {
    let setup = setup().await;
    let mut job = setup.job().await;
    let url = setup.site.url();
    run(&mut job, &[&["open", &url]]).await;

    let open = job.gate.open();
    let started = Instant::now();
    let outcome = job
        .driver
        .run(
            &steps(&[&["wait", "60000"]]),
            started + Duration::from_secs(3),
        )
        .await;
    assert!(matches!(outcome, Err(DriverError::TimedOut)), "{outcome:?}");
    assert!(started.elapsed() < Duration::from_secs(10));
    let programs = programs_of(job.browser.folder());
    assert!(
        !programs
            .iter()
            .any(|(_, name)| name.contains("agent-browser"))
    );
    let again = job.driver.run(&steps(&[&["snapshot"]]), soon()).await;
    assert!(matches!(again, Err(DriverError::Gone)));
    drop(open);
    end(job).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires the pinned programs in TICKETD_BROWSER_USE_PROGRAMS; run explicitly with --include-ignored"]
async fn closing_the_gate_during_a_step_makes_it_fail() {
    let setup = setup().await;
    let mut job = setup.job().await;
    let url = setup.site.url();
    run(&mut job, &[&["open", &url]]).await;

    let _open = job.gate.open();
    let what = steps(&[&["wait", "--text", "Never there"]]);
    let started = Instant::now();
    let step = job.driver.run(&what, started + Duration::from_secs(8));
    let stop = async {
        tokio::time::sleep(Duration::from_secs(1)).await;
        job.gate.close();
    };
    let (outcome, ()) = tokio::join!(step, stop);
    assert!(failed(&outcome), "{outcome:?}");
    assert!(started.elapsed() < Duration::from_secs(15));
    end(job).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires the pinned programs in TICKETD_BROWSER_USE_PROGRAMS; run explicitly with --include-ignored"]
async fn a_killed_browser_ends_the_step_and_the_job() {
    let setup = setup().await;
    let mut job = setup.job().await;
    let url = setup.site.url();
    run(&mut job, &[&["open", &url]]).await;

    let _open = job.gate.open();
    let what = steps(&[&["wait", "--text", "Never there"]]);
    let started = Instant::now();
    let step = job.driver.run(&what, started + Duration::from_secs(60));
    let folder = job.browser.folder().to_owned();
    let kill = async {
        tokio::time::sleep(Duration::from_secs(1)).await;
        // The browser's first program, the one that no other one of the browser started.
        let system = system();
        let ours: HashSet<Pid> = programs_of(&folder)
            .into_iter()
            .filter(|(_, name)| name.contains("headless"))
            .map(|(pid, _)| pid)
            .collect();
        let root = ours
            .iter()
            .find(|pid| {
                system
                    .process(**pid)
                    .and_then(|process| process.parent())
                    .is_none_or(|parent| !ours.contains(&parent))
            })
            .unwrap();
        assert!(system.process(*root).unwrap().kill());
        tokio::time::timeout(Duration::from_secs(10), job.browser.line().gone())
            .await
            .unwrap();
    };
    let (outcome, ()) = tokio::join!(step, kill);
    assert!(failed(&outcome), "{outcome:?}");
    // It ended by itself, not at its deadline. How long the kill takes is the computer's matter.
    assert!(
        !matches!(outcome, Err(DriverError::TimedOut)),
        "{outcome:?}"
    );
    end(job).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires the pinned programs in TICKETD_BROWSER_USE_PROGRAMS; run explicitly with --include-ignored"]
async fn ending_the_driver_leaves_the_page_for_the_next_one() {
    let setup = setup().await;
    let mut job = setup.job().await;
    let url = setup.site.url();
    run(&mut job, &[&["open", &url], &["fill", "#t", "Birch"]]).await;

    job.driver.end().await;
    let programs = programs_of(job.browser.folder());
    assert!(
        !programs
            .iter()
            .any(|(_, name)| name.contains("agent-browser"))
    );
    assert_eq!(page(&job.browser, "t.value").await, json!("Birch"));

    (job.gate, job.driver) = setup.driver(&job.browser).await;
    let replies = run(&mut job, &[&["snapshot", "-i"]]).await;
    let snapshot = replies[0].result["snapshot"].as_str().unwrap();
    assert!(snapshot.contains("Birch"), "{snapshot}");
    end(job).await;
}

/// The driver's name for its session: its background program leaves a `.port` file under it.
fn session(job: &Job) -> String {
    let files = std::fs::read_dir(job.browser.folder()).unwrap();
    let port = files
        .map(|entry| entry.unwrap().path())
        .find(|path| path.extension().is_some_and(|it| it == "port"))
        .unwrap();
    port.file_stem().unwrap().to_string_lossy().into_owned()
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires the pinned programs in TICKETD_BROWSER_USE_PROGRAMS; run explicitly with --include-ignored"]
async fn two_browsers_share_no_cookies_and_no_storage() {
    let setup = setup().await;
    let mut first = setup.job().await;
    let mut second = setup.job().await;
    let url = setup.site.url();
    run(&mut first, &[&["open", &url]]).await;
    run(&mut second, &[&["open", &url]]).await;
    page(&first.browser, "document.cookie = 'who=first'").await;
    assert_eq!(
        page(&first.browser, "document.cookie").await,
        json!("who=first")
    );
    assert_eq!(page(&second.browser, "document.cookie").await, json!(""));
    page(&first.browser, "localStorage.setItem('who', 'first')").await;
    let kept = "localStorage.getItem('who')";
    assert_eq!(page(&first.browser, kept).await, json!("first"));
    assert_eq!(page(&second.browser, kept).await, json!(null));
    let mut folders = HashSet::from([first.browser.folder().to_owned()]);
    let mut sessions = HashSet::from([session(&first)]);
    folders.insert(second.browser.folder().to_owned());
    sessions.insert(session(&second));
    end(first).await;
    // Also one that comes after another has gone.
    let mut third = setup.job().await;
    run(&mut third, &[&["open", &url]]).await;
    folders.insert(third.browser.folder().to_owned());
    sessions.insert(session(&third));
    assert_eq!((folders.len(), sessions.len()), (3, 3), "{sessions:?}");
    end(third).await;
    end(second).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires the pinned programs in TICKETD_BROWSER_USE_PROGRAMS; run explicitly with --include-ignored"]
async fn a_browser_that_nobody_wants_any_more_leaves_nothing() {
    let setup = setup().await;
    let started = Browser::start(
        &setup.programs,
        Path::new(env!("CARGO_BIN_EXE_ticketd-browser-launcher")),
        setup.jobs.path(),
        setup.site.port,
        std::future::ready(()),
    )
    .await;
    assert!(matches!(started, Err(browser::StartError::Unwanted)));
    assert_eq!(std::fs::read_dir(setup.jobs.path()).unwrap().count(), 0);
}

#[cfg(windows)]
#[tokio::test]
async fn a_browser_that_windows_does_not_start_is_told_apart() {
    // Windows starts no folder, and says the same as for a program without the right to run.
    let folder = tempfile::tempdir().unwrap();
    let jobs = tempfile::tempdir().unwrap();
    let programs = Programs {
        driver: folder.path().to_owned(),
        browser: folder.path().to_owned(),
    };
    let started = Browser::start(
        &programs,
        Path::new(env!("CARGO_BIN_EXE_ticketd-browser-launcher")),
        jobs.path(),
        1,
        std::future::pending(),
    )
    .await;
    assert!(matches!(started, Err(browser::StartError::Refused)));
    assert_eq!(std::fs::read_dir(jobs.path()).unwrap().count(), 0);

    // Where no profile can be prepared, nothing is even tried: Windows would have refused it.
    let file = jobs.path().join("a-file");
    std::fs::write(&file, "").unwrap();
    let launcher = Path::new(env!("CARGO_BIN_EXE_ticketd-browser-launcher"));
    let started = Browser::start(&programs, launcher, &file, 1, std::future::pending()).await;
    assert!(matches!(started, Err(browser::StartError::Io(_))));
    assert_eq!(std::fs::read_dir(jobs.path()).unwrap().count(), 1);
}
