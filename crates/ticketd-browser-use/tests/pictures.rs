//! What an agent gets as a picture of a page, with the real driver and the real browser. The tests are
//! ignored: they need `TICKETD_BROWSER_USE_PROGRAMS`, the folder with the programs. They compare pixels
//! and print nothing of a page.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use ticketd_browser_use::{
    Allowed, AllowedSite, Answer, Asker, BrowserJobs, Control, Ended, May, Refused, Setup, Source,
    Verdict, Which, Who,
};
use ticketd_core::browser_use::{BrowserAction, KeepOn, Reference};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    sync::watch,
};
use uuid::Uuid;

const MARK: [u8; 3] = [200, 30, 120];
const NEIGHBOR: [u8; 3] = [0, 160, 0];
const BEHIND: [u8; 3] = [255, 230, 0];
const BLACK: [u8; 3] = [0, 0, 0];

/// Four rows of 30 pixels, 50 apart. In each, something that may be secret on a yellow ground, and a green
/// box right of it. The first three are secret. Right of them are three fields and a sentence that only
/// their label or a repeat makes secret.
const ROWS: &str = r#"<style>body{margin:0;font:16px/30px monospace}
input,.left{position:absolute;left:20px;width:300px;height:30px;margin:0;padding:0;border:0;background:rgb(255,230,0);font:16px/30px monospace;white-space:nowrap}
.right{position:absolute;left:330px;width:60px;height:30px;background:rgb(0,160,0)}</style>
<input name="password" value="made-up-Pa55" style="top:20px"><div class="right" style="top:20px"></div>
<div class="left" style="top:70px">Go to /reset?token=made-up-token</div><div class="right" style="top:70px"></div>
<input autocomplete="one-time-code" value="491823" style="top:120px"><div class="right" style="top:120px"></div>
<input aria-label="Title" value="Oak and more Oak" style="top:170px"><div class="right" style="top:170px"></div>
<input aria-label="API key" value="made-up-key-1" style="left:700px;top:20px">
<div class="left" style="left:700px;top:70px;text-transform:uppercase">made-up-key-1</div>
<div class="left" role="textbox" contenteditable aria-label="Token" style="left:700px;top:120px">made-up-key-2</div>
<select aria-label="Secret word" style="position:absolute;left:700px;top:170px;width:300px;height:30px"><option>made-up-key-3</option></select>
<div style="position:absolute;left:500px;top:20px;width:100px;height:100px;background:rgb(200,30,120)"></div>"#;

/// Where the text of each row is: the left part of its box.
const TEXTS: [(u32, u32); 4] = [(24, 26), (24, 76), (24, 126), (24, 176)];

fn page(path: &str) -> Option<String> {
    let watching = r#"<p role="status" style="position:absolute;top:300px" id="said">resized 0, ratio 1</p>
<script>let n = 0; const tell = () => said.textContent = "resized " + n + ", ratio " + devicePixelRatio;
addEventListener("resize", () => { n++; tell(); }); visualViewport.addEventListener("resize", () => { n++; tell(); });
matchMedia("(resolution: 1dppx)").addEventListener("change", () => { n++; tell(); });
new ResizeObserver((all) => { if (all[0].contentRect.width !== innerWidth) { n++; tell(); } }).observe(document.documentElement);</script>"#;
    Some(match path {
        "/rows" => format!(
            r#"<!doctype html><title>Rows</title>{ROWS}<button style="position:absolute;left:20px;top:230px;width:120px;height:40px;border:0;background:rgb(200,30,120)">Save</button>
<button style="position:absolute;left:20px;top:900px">Below</button>{watching}<div style="position:absolute;left:1100px;top:600px;width:40px;height:40px;background:blue;animation:go .5s infinite alternate linear"></div><style>@keyframes go {{ to {{ transform: translateX(100px) }} }}</style>"#
        ),
        "/scrolled" => format!(
            r#"<!doctype html><title>Scrolled</title><div style="height:3000px"></div><div style="position:absolute;left:0;top:600px">{ROWS}</div>
<script>scrollTo(0, 600)</script>"#
        ),
        "/framed" => format!(
            r#"<!doctype html><title>Framed</title><style>body{{margin:0}}</style><iframe style="position:absolute;left:40px;top:60px;width:700px;height:320px;border:0" srcdoc='{ROWS}'></iframe>"#
        ),
        "/sandboxed" => r#"<!doctype html><title>Sandboxed</title><style>body{margin:0}</style><iframe sandbox="allow-scripts" style="position:absolute;left:40px;top:60px;width:700px;height:320px;border:0" src="/rows"></iframe>"#
            .to_owned(),
        "/moving" => r#"<!doctype html><title>Moving</title><input type="password" value="made-up-Pa55" style="position:absolute;top:20px">
<script>let at = 0; setInterval(() => document.querySelector("input").style.left = (at = (at + 7) % 900) + "px", 5)</script>"#
            .to_owned(),
        // What is drawn in the browser's own trees: a text area, a list, a placeholder. The password
        // makes the two values known.
        "/drawn" => format!(
            r#"<!doctype html><title>Drawn</title>{FIELD_STYLE}<input type="password" value="made-up-Pa55" style="top:20px">
<textarea aria-label="Notes" style="top:70px">curl /reset?token=abc123</textarea>
<select aria-label="Choice" style="top:120px"><option>made-up-Pa55</option></select>
<input aria-label="Search" placeholder="made-up-Pa55" style="top:170px">"#
        ),
        // One secret in several text nodes.
        "/split" => format!(
            r#"<!doctype html><title>Split</title>{FIELD_STYLE}<input type="password" value="made-up-Pa55" style="top:20px">
<div style="top:170px">Oak</div><a href="/rows" style="top:70px"></a><div style="top:120px">made-<b>up-</b><wbr>Pa55</div>
<script>document.querySelector("a").append("/reset?token=", "abc123")</script>"#
        ),
        "/walking" => r#"<!doctype html><title>Walking</title><button style="position:absolute;top:100px">Go</button>
<script>setInterval(() => document.querySelector("button").style.left = (performance.now() / 20) % 900 + "px", 5)</script>"#
            .to_owned(),
        _ => return None,
    })
}

/// Fields and lines, 50 pixels apart, on a yellow ground.
const FIELD_STYLE: &str = r#"<style>body{margin:0;font:16px/30px monospace}
input,textarea,select,div,a{position:absolute;left:20px;width:300px;height:30px;margin:0;padding:0;border:0;background:rgb(255,230,0);font:16px/30px monospace;white-space:nowrap;overflow:hidden}</style>"#;

async fn serve() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            tokio::spawn(async move {
                let mut request = vec![0; 8192];
                let size = stream.read(&mut request).await.unwrap_or(0);
                let request = String::from_utf8_lossy(&request[..size]).into_owned();
                let path = request.split(' ').nth(1).unwrap_or_default();
                let (status, body) = match page(path) {
                    Some(body) => ("200 OK", body),
                    None => ("404 Not Found", String::new()),
                };
                let answer = format!(
                    "HTTP/1.1 {status}\r\ncontent-type: text/html\r\nconnection: close\r\ncontent-length: {}\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(answer.as_bytes()).await;
            });
        }
    });
    origin
}

/// An agent in a Turn that runs, which hears this when it asks for a site.
#[derive(Clone)]
struct Agent(Verdict);

impl Asker for Agent {
    fn who(&self) -> Who {
        Who {
            chat: "chat".to_owned(),
            agent: None,
            turn: 1,
            message: None,
        }
    }

    fn while_allowed<T>(&self, effect: impl FnOnce() -> T) -> Result<T, Refused> {
        Ok(effect())
    }

    async fn ended(&self) {
        std::future::pending().await
    }

    async fn may_use(&self, _: Uuid, _: &str, _: &str) -> Result<Verdict, Refused> {
        Ok(self.0)
    }

    async fn may_keep(&self, _: Uuid, _: &str, _: usize, _: &KeepOn) -> Result<bool, Refused> {
        Ok(false)
    }

    async fn keep(&self, _: String, _: String, _: Vec<u8>, _: &KeepOn) -> Result<String, Refused> {
        Err(Refused::new("not_saved", "nothing is kept here"))
    }
}

struct Desk {
    jobs: BrowserJobs,
    allowed: watch::Sender<Allowed>,
    folder: tempfile::TempDir,
    origin: String,
    agent: Agent,
}

struct Image {
    width: u32,
    height: u32,
    channels: usize,
    pixels: Vec<u8>,
}

impl Image {
    fn read(path: &Path) -> Self {
        let file = std::io::BufReader::new(std::fs::File::open(path).unwrap());
        let mut reader = png::Decoder::new(file).read_info().unwrap();
        let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut pixels).unwrap();
        Self {
            width: info.width,
            height: info.height,
            channels: info.color_type.samples(),
            pixels,
        }
    }

    fn at(&self, x: u32, y: u32) -> [u8; 3] {
        assert!(x < self.width && y < self.height);
        let at = (y * self.width + x) as usize * self.channels;
        self.pixels[at..at + 3].try_into().unwrap()
    }

    /// The three secrets are black, their neighbors and the harmless row aren't.
    fn hides_the_rows(&self, left: u32, top: u32) {
        for (row, (x, y)) in TEXTS.into_iter().enumerate() {
            let text = self.at(left + x, top + y);
            if row < 3 {
                assert_eq!(text, BLACK, "row {row}");
            } else {
                assert_eq!(text, BEHIND, "row {row}");
            }
            assert_eq!(self.at(left + 360, top + y), NEIGHBOR, "beside row {row}");
        }
        assert_eq!(self.at(left + 550, top + 70), MARK);
        for (x, y) in [(704, 26), (704, 76), (704, 126), (712, 176)] {
            assert_eq!(self.at(left + x, top + y), BLACK, "labelled at {y}");
        }
    }
}

fn screenshot(part: Option<Reference>, scale: u8) -> BrowserAction {
    BrowserAction::Screenshot { part, scale }
}

fn file(answer: &Answer) -> PathBuf {
    assert_eq!(answer.code, None);
    let path = answer.text.split("\nFile: ").nth(1).unwrap();
    PathBuf::from(path.lines().next().unwrap())
}

impl Desk {
    async fn new() -> Self {
        let programs = std::env::var_os("TICKETD_BROWSER_USE_PROGRAMS")
            .expect("TICKETD_BROWSER_USE_PROGRAMS names the folder with the programs");
        let origin = serve().await;
        let allowed = watch::Sender::new(Allowed {
            on: true,
            sites: vec![AllowedSite {
                origin: origin.clone(),
                may: May::Look,
                throwaway: false,
                pictures: true,
            }],
        });
        let folder = tempfile::tempdir().unwrap();
        let jobs = BrowserJobs::start(Setup {
            programs: Some(Source::Folder(programs.into())),
            launcher: env!("CARGO_BIN_EXE_ticketd-browser-launcher").into(),
            folder: folder.path().to_owned(),
            allowed: allowed.subscribe(),
            never: None,
            is_locked: Box::new(|| false),
        });
        Self {
            jobs,
            allowed,
            folder,
            origin,
            agent: Agent(Verdict::No),
        }
    }

    async fn ask(&self, action: BrowserAction) -> Answer {
        let answer = self.jobs.answer(self.agent.clone(), Uuid::new_v4(), action);
        tokio::time::timeout(Duration::from_secs(90), answer)
            .await
            .unwrap()
    }

    async fn open(&self, path: &str) -> Answer {
        let answer = self
            .ask(BrowserAction::Open {
                address: format!("{}{path}", self.origin),
                purpose: "Look".to_owned(),
                record: None,
                confirm: false,
            })
            .await;
        assert_eq!(answer.code, None);
        answer
    }

    fn pictures_allowed(&self, pictures: bool) {
        self.allowed.send_modify(|allowed| {
            allowed.sites[0].pictures = pictures;
        });
    }

    /// Every picture that any browser has on disk.
    fn files(&self) -> usize {
        std::fs::read_dir(self.folder.path())
            .unwrap()
            .filter_map(|job| std::fs::read_dir(job.unwrap().path().join("pictures")).ok())
            .map(Iterator::count)
            .sum()
    }

    async fn close(&self) {
        self.jobs.end(Which::All, Ended::Quitting).await;
        assert_eq!(std::fs::read_dir(self.folder.path()).unwrap().count(), 0);
    }
}

/// The reference of the control whose line says this.
fn reference(open: &Answer, line: &str) -> Reference {
    let line = (open.text.lines())
        .find(|it| it.trim_start().starts_with(line))
        .unwrap();
    let from = line.rfind('[').unwrap() + 1;
    line[from..line.len() - 1].parse().unwrap()
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires the pinned programs in TICKETD_BROWSER_USE_PROGRAMS; run explicitly with --include-ignored"]
async fn secrets_are_black_and_the_rest_is_as_drawn() {
    let desk = Desk::new().await;
    for (path, left, top) in [
        ("/rows", 0, 0),
        ("/scrolled", 0, 0),
        ("/framed", 40, 60),
        ("/sandboxed", 40, 60),
    ] {
        desk.open(path).await;
        let answer = desk.ask(screenshot(None, 1)).await;
        assert!(answer.text.contains("Claude Code: Read, Codex: view_image"));
        assert!(
            answer.text.contains("1280 x 720 pixels at scale 1"),
            "{path}"
        );
        assert!(answer.text.contains("Black places"), "{path}");
        let picture = Image::read(&file(&answer));
        assert_eq!((picture.width, picture.height), (1280, 720));
        picture.hides_the_rows(left, top);
    }
    desk.close().await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires the pinned programs in TICKETD_BROWSER_USE_PROGRAMS; run explicitly with --include-ignored"]
async fn what_fields_and_lists_and_split_texts_show_is_black() {
    let desk = Desk::new().await;
    for (path, black) in [
        ("/drawn", [(24, 76), (30, 134), (24, 184)].as_slice()),
        // The value in the link's address, a text of its own, and the known secret in three.
        ("/split", &[(150, 84), (190, 84), (24, 134), (100, 134)]),
    ] {
        desk.open(path).await;
        let picture = Image::read(&file(&desk.ask(screenshot(None, 1)).await));
        for &(x, y) in black {
            assert_eq!(picture.at(x, y), BLACK, "{path} at {x}, {y}");
        }
    }
    let picture = Image::read(&file(&desk.ask(screenshot(None, 1)).await));
    assert_eq!(picture.at(24, 184), BEHIND, "a harmless line");
    desk.close().await;
}

/// The driver measures a control in a frame from the frame's corner, and a moving one only once.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires the pinned programs in TICKETD_BROWSER_USE_PROGRAMS; run explicitly with --include-ignored"]
async fn a_control_that_cannot_be_placed_is_not_pictured() {
    let desk = Desk::new().await;
    for (path, line) in [
        ("/framed", "textbox \"Title\""),
        ("/walking", "button \"Go\""),
    ] {
        let open = desk.open(path).await;
        let control = reference(&open, line);
        let answer = desk.ask(screenshot(Some(control), 1)).await;
        assert_eq!(answer.code, Some("held_back"), "{path}");
    }
    assert_eq!(desk.files(), 0);
    desk.close().await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires the pinned programs in TICKETD_BROWSER_USE_PROGRAMS; run explicitly with --include-ignored"]
async fn a_field_that_keeps_moving_holds_the_picture_back() {
    let desk = Desk::new().await;
    desk.open("/moving").await;
    let answer = desk.ask(screenshot(None, 1)).await;
    assert_eq!(answer.code, Some("held_back"));
    assert_eq!(desk.files(), 0);
    desk.close().await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires the pinned programs in TICKETD_BROWSER_USE_PROGRAMS; run explicitly with --include-ignored"]
async fn one_control_at_both_scales_and_neither_the_page_nor_the_person_notices() {
    let desk = Desk::new().await;
    let open = desk.open("/rows").await;
    let save = reference(&open, "button \"Save\"");
    let below = reference(&open, "button \"Below\"");
    let id = desk.jobs.browsers().borrow()[0].id;
    let mut live = desk.jobs.pictures(id).unwrap();
    let first = frame(&mut live).await.unwrap();
    let seen = tokio::spawn(async move {
        let mut frames = Vec::new();
        while let Some(next) = frame(&mut live).await {
            frames.push(next);
        }
        frames
    });

    for scale in [1, 2] {
        let answer = desk.ask(screenshot(Some(save), scale)).await;
        let picture = Image::read(&file(&answer));
        let scale = u32::from(scale);
        // The button with eight pixels around it.
        assert_eq!((picture.width, picture.height), (136 * scale, 56 * scale));
        assert!(
            answer
                .text
                .contains(&format!("{} x {}", 136 * scale, 56 * scale))
        );
        assert!(answer.text.contains("button \"Save\""));
        assert_eq!(picture.at(14 * scale, 14 * scale), MARK);
        assert_eq!(picture.at(3 * scale, 3 * scale), [255, 255, 255]);
    }
    // Black stays at its place in a part at twice the size.
    let row = reference(&open, "textbox \"Title\"");
    let picture = Image::read(&file(&desk.ask(screenshot(Some(row), 2)).await));
    assert_eq!((picture.width, picture.height), (632, 92));
    assert_eq!(picture.at(24, 28), BEHIND);
    let row = reference(&open, "textbox \"API key\"");
    let picture = Image::read(&file(&desk.ask(screenshot(Some(row), 2)).await));
    assert_eq!((picture.width, picture.height), (632, 92));
    assert_eq!(picture.at(24, 28), BLACK);
    assert_ne!(picture.at(24, 6), BLACK, "above the field");

    let outside = desk.ask(screenshot(Some(below), 1)).await;
    assert_eq!(outside.code, Some("held_back"));
    let large = desk.ask(screenshot(None, 2)).await;
    assert_eq!(large.code, Some("too_large"));

    tokio::time::sleep(Duration::from_secs(1)).await;
    let notices = desk
        .ask(BrowserAction::Snapshot {
            part: None,
            find: Some("resized".to_owned()),
        })
        .await;
    assert!(
        notices.text.contains("resized 0, ratio 1"),
        "the page noticed"
    );
    desk.close().await;
    let frames = seen.await.unwrap();
    assert!(
        frames.len() > 10,
        "too few frames to tell: {}",
        frames.len()
    );
    for next in frames {
        assert_eq!(
            next.dimensions(),
            first.dimensions(),
            "the live picture jumped"
        );
        // The mark, the button and a neighbor, where they were.
        for (x, y) in [(550, 70), (30, 240), (360, 26)] {
            let off = (next.get_pixel(x, y).0.iter())
                .zip(first.get_pixel(x, y).0)
                .any(|(a, b)| a.abs_diff(b) > 12);
            assert!(!off, "the live picture jumped at {x}, {y}");
        }
    }
}

/// The next picture that the person sees. `None` when the browser is gone.
async fn frame(live: &mut ticketd_browser_use::Pictures) -> Option<image::RgbImage> {
    loop {
        if let Some(picture) = live.next().await? {
            let jpeg =
                base64::Engine::decode(&base64::engine::general_purpose::STANDARD, &picture.jpeg)
                    .unwrap();
            return Some(image::load_from_memory(&jpeg).unwrap().to_rgb8());
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires the pinned programs in TICKETD_BROWSER_USE_PROGRAMS; run explicitly with --include-ignored"]
async fn the_permission_counts_when_the_picture_is_taken() {
    let desk = Desk::new().await;
    desk.pictures_allowed(false);
    let open = desk.open("/rows").await;
    let refused = desk.ask(screenshot(None, 1)).await;
    assert_eq!(refused.code, Some("no_pictures"));
    assert_eq!(desk.files(), 0);
    desk.pictures_allowed(true);
    let save = reference(&open, "button \"Save\"");
    // Only the latest twenty stay.
    let mut last = PathBuf::new();
    for _ in 0..21 {
        last = file(&desk.ask(screenshot(Some(save), 1)).await);
    }
    assert_eq!(desk.files(), 20);
    assert!(last.ends_with("21.png") && !last.with_file_name("1.png").exists());
    desk.pictures_allowed(false);
    assert_eq!(
        desk.ask(screenshot(None, 1)).await.code,
        Some("no_pictures")
    );
    desk.close().await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires the pinned programs in TICKETD_BROWSER_USE_PROGRAMS; run explicitly with --include-ignored"]
async fn a_yes_for_the_task_covers_pictures_only_when_it_says_so() {
    for pictures in [true, false] {
        let mut desk = Desk::new().await;
        desk.allowed.send_modify(|allowed| allowed.sites.clear());
        desk.agent = Agent(Verdict::ThisTask { pictures });
        desk.open("/rows").await;
        // Also after the agent opens the page again, without a new question.
        desk.open("/rows").await;
        let answer = desk.ask(screenshot(None, 1)).await;
        assert_eq!(answer.code, (!pictures).then_some("no_pictures"));
        desk.close().await;
    }
}

/// On one thread, so that the pause lands while the picture is being taken.
#[tokio::test]
#[ignore = "requires the pinned programs in TICKETD_BROWSER_USE_PROGRAMS; run explicitly with --include-ignored"]
async fn nobody_gets_a_picture_of_a_page_that_a_person_took() {
    let desk = Desk::new().await;
    desk.open("/rows").await;
    let id = desk.jobs.browsers().borrow()[0].id;
    let mut views = desk.jobs.browsers();
    let pause = async {
        let taking = views.wait_for(|views| views[0].doing.is_some());
        taking.await.unwrap().first().unwrap();
        desk.jobs.control(id, Control::Pause).await.unwrap();
    };
    let (answer, ()) = tokio::join!(desk.ask(screenshot(None, 1)), pause);
    assert_eq!(answer.code, Some("paused"));
    desk.jobs.control(id, Control::TakeOver).await.unwrap();
    assert_eq!(desk.ask(screenshot(None, 1)).await.code, Some("taken_over"));
    desk.jobs.control(id, Control::Stop).await.unwrap();
    assert_eq!(desk.ask(screenshot(None, 1)).await.code, Some("stopped"));
    assert_eq!(desk.files(), 0);
    desk.close().await;
}
