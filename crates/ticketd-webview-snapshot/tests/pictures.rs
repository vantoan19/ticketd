//! Takes pictures in a real window, on the platforms that can (ADR 0080). It is its
//! own program because the event loop must own the main thread. It listens on the
//! loopback interface only and touches no Workspace.

use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpListener};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use tauri::{Manager, Url, test};
use ticketd_core::DesignFaultKind::{self, Blank, CutOff, MissingFile, PageError};
use ticketd_core::{DrawnPage, design_faults};
use ticketd_webview_snapshot::{Missed, PictureWindow, Shot};

const NAME: &str = "a_window_nobody_sees_draws_pages_and_refuses_unfinished_ones";
/// White or, in the dark theme, blue, with a red square painted in an animation frame.
const PAGE: &str = "<!doctype html><meta charset=utf-8><style>
body{margin:0;background:#fff}@media (prefers-color-scheme:dark){body{background:#00f}}
canvas{position:fixed;left:100px;top:100px}</style><canvas width=200 height=100></canvas>
<script>requestAnimationFrame(()=>{const c=document.querySelector('canvas').getContext('2d');
c.fillStyle='#f00';c.fillRect(0,0,200,100)})</script>";
const UNFINISHED: &str = "<!doctype html><p>Waiting</p><img src=/never>";
const TIMED: u32 = 20;
const RELOADS: &str = "<!doctype html><p>Again</p><script>location.reload()</script>";
const LEAVES: &str =
    "<!doctype html><p>Away</p><script>location.href='https://example.com/'</script>";
const HUNG: &str = "<!doctype html><p>Busy</p><script>onload=()=>{for(;;){}}</script>";

/// A screen taller than many monitors, with a red band at its foot.
const TALL: &str = "<!doctype html><body style=margin:0;background:#fff>\
    <div style=position:fixed;left:0;right:0;bottom:0;height:60px;background:#f00></div>";
/// Draws, and a while later takes its thread for ever.
const HANGS_LATER: &str =
    "<!doctype html><p>Soon</p><script>onload=()=>setTimeout(()=>{for(;;){}},3000)</script>";
/// Draws, and a while later reloads itself again and again.
const RELOADS_LATER: &str =
    "<!doctype html><p>Soon</p><script>onload=()=>setTimeout(()=>location.reload(),3000)</script>";
/// Every way to a frame's own window, asked at once and later: none may offer WebRTC.
const FRAMES: &str = "<!doctype html><p>Ready</p><script>
const found=[];const has=(how,at)=>{let w;try{w=at()}catch{return}
if(w&&(w.RTCPeerConnection||w.webkitRTCPeerConnection))found.push(how)};
const add=(set)=>{const f=document.createElement('iframe');set?.(f);document.body.appendChild(f);return f};
const blank=add();has('at once',()=>blank.contentWindow);has('by document',()=>blank.contentDocument.defaultView);
has('by number',()=>window[0]);const made=add(f=>f.srcdoc='<p>x</p>');has('srcdoc at once',()=>made.contentWindow);
made.onload=()=>{has('srcdoc loaded',()=>made.contentWindow);has('later',()=>blank.contentWindow);
if(found.length)throw new Error('WebRTC '+found.join())}</script>";
/// Keeps a cookie, and one that says so when it finds it.
const KEEPS: &str = "<!doctype html><p>Kept</p><script>document.cookie='k=1;path=/'</script>";
const FINDS: &str =
    "<!doctype html><p>Clean</p><script>if(document.cookie)throw new Error('cookie')</script>";

/// Pages of a Design with one thing wrong each, and what a look says about them.
const BROKEN: [(&str, &str, &[DesignFaultKind]); 4] = [
    ("blank", "<!doctype html><body><div></div>", &[Blank]),
    (
        "page-error",
        "<!doctype html><p>Total</p><script>Promise.reject(new Error('no rate'));total()</script>",
        &[PageError, PageError],
    ),
    (
        "missing-file",
        "<!doctype html><p>Pay</p><img src=gone.png>\
         <link rel=stylesheet href=https://styles.example.com/look.css>",
        &[MissingFile, MissingFile],
    ),
    (
        "cut-off",
        "<!doctype html><body style=margin:0><div style=width:120px;overflow:hidden;white-space:nowrap>\
         A long label that its box cuts</div><div style=width:700px;background:#eee>Wide</div>",
        &[CutOff, CutOff],
    ),
];
/// Pages that do on purpose what looks like a fault.
const GOOD: [(&str, &str); 5] = [
    (
        "dots",
        "<!doctype html><body style=margin:0><h1>Cart</h1>\
         <p style=width:90px;overflow:hidden;white-space:nowrap;text-overflow:ellipsis>A very long product name</p>\
         <span style=position:absolute;width:1px;height:1px;overflow:hidden;white-space:nowrap>For screen readers</span>\
         <div style=width:200px;overflow:auto;white-space:nowrap>One, two, three, four, five, six, seven, eight</div>",
    ),
    (
        "carousel",
        "<!doctype html><style>body{margin:0;overflow-x:hidden}.track{display:flex;width:900px}\
         .track p{width:300px;flex:none;margin:0}</style><div style=width:300px;overflow:hidden>\
         <div class=track><p>First</p><p>Second</p><p>Third</p></div></div>\
         <div style='position:fixed;top:0;left:0;width:200px;transform:translateX(420px)'>Menu</div>\
         <div style=width:200px;overflow:hidden><div style='width:600px;white-space:nowrap;transform:translateX(-30px)'>\
         A label on a board that was moved into place</div></div>\
         <div style=width:200px;overflow:hidden;white-space:nowrap;transform:scale(.1)>\
         A miniature of a page holds more words than would ever fit in it</div>",
    ),
    (
        "color",
        "<!doctype html><body style=margin:0;background:#135;color:#fff><p>Paid</p>\
         <div style=height:900px></div>",
    ),
    // What the app's own injected scripts are told in a window with no permissions.
    (
        "refused",
        "<!doctype html><p>Ready</p><script>Promise.reject('notification.is_permission_granted not allowed. \
         Permissions associated with this command: notification:default')</script>",
    ),
    // The window refuses every permission, and has no way past the content policy.
    (
        "closed",
        "<!doctype html><p>Ready</p><script>if (window.RTCPeerConnection || window.webkitRTCPeerConnection) \
         throw new Error('WebRTC');navigator.mediaDevices?.getUserMedia({audio:true})\
         .then(()=>{throw new Error('microphone')},()=>{})</script>",
    ),
];

fn main() {
    let arguments: Vec<String> = std::env::args().collect();
    // What cargo-nextest asks of a test program of its own.
    if arguments.iter().any(|argument| argument == "--list") {
        if !arguments.iter().any(|argument| argument == "--ignored") {
            println!("{NAME}: test");
        }
        return;
    }
    if !cfg!(any(target_os = "macos", windows)) {
        println!("Pictures need WKWebView or WebView2.");
        return;
    }
    std::process::exit(run());
}

fn run() -> i32 {
    let base = serve();
    // The exit code of a Tauri app does not reach the test on Windows, and an app
    // that quits early would end with success: only a finished check passes.
    let passed = Arc::new(AtomicBool::new(false));
    let done = Arc::clone(&passed);
    let builder = tauri::Builder::default();
    #[cfg(target_os = "macos")]
    let builder = builder.activate_ignoring_other_apps(false);
    let built = builder
        .setup(move |app| {
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);
            let app = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                match check(&app, &base).await {
                    Ok(()) => done.store(true, Ordering::SeqCst),
                    Err(failure) => eprintln!("{failure}"),
                }
                app.exit(0);
            });
            Ok(())
        })
        .build(test::mock_context(test::noop_assets()));
    match built {
        Ok(app) => {
            app.run_return(|_, _| {});
            i32::from(!passed.load(Ordering::SeqCst))
        }
        Err(error) => {
            eprintln!("could not start: {error}");
            1
        }
    }
}

async fn check(app: &tauri::AppHandle, base: &str) -> Result<(), String> {
    // Opened first and kept: on Windows the app quits when its last window closes.
    let window = PictureWindow::open(app, "design-pictures-test")?;
    // Each of these is said, whatever the others and the checks after them do.
    let failures: Vec<String> = [
        tall(app, base).await,
        left_over(app, base).await,
        frames(app, base).await,
        clean(app, base).await,
    ]
    .into_iter()
    .filter_map(Result::err)
    .collect();
    for failure in &failures {
        eprintln!("{failure}");
    }
    let shot = |path: &str, dark| -> Result<Shot, String> {
        Ok(Shot {
            url: Url::parse(&format!("{base}/{path}")).map_err(|error| error.to_string())?,
            viewport: (400, 300),
            width: 200,
            dark,
            read: None,
        })
    };
    for (dark, background) in [(false, [true, true, true]), (true, [false, false, true])] {
        let png = window
            .picture(&shot("page", dark)?)
            .await
            .map_err(|missed| format!("dark={dark}: {missed}"))?;
        let (width, height, pixels) = decode(&png)?;
        let strong = |x: u32, y: u32| {
            let at = ((y * width + x) * 4) as usize;
            [0, 1, 2].map(|channel| pixels.get(at + channel).is_some_and(|value| *value > 180))
        };
        // Allow the same pixel rounding as right_size and the tall viewport below.
        if width.abs_diff(200) > 2 || height.abs_diff(150) > 2 {
            return Err(format!("dark={dark}: {width}x{height}"));
        }
        // The square is there only if an animation frame ran and was drawn.
        if strong(100, 75) != [true, false, false] || strong(5, 5) != background {
            return Err(format!(
                "dark={dark}: square {:?}, background {:?}",
                strong(100, 75),
                strong(5, 5)
            ));
        }
    }
    let started = Instant::now();
    for number in 1..=TIMED {
        window
            .picture(&shot("page", false)?)
            .await
            .map_err(|missed| format!("picture {number} of {TIMED}: {missed}"))?;
    }
    println!(
        "{TIMED} pictures at {:.1} a second in one view",
        f64::from(TIMED) / started.elapsed().as_secs_f64()
    );
    match window.picture(&shot("unfinished", false)?).await {
        Err(Missed::NotDrawn(_)) => {}
        other => {
            return Err(format!(
                "an unfinished page gave {:?}",
                other.map(|png| png.len())
            ));
        }
    }
    // A page that hangs its own thread is told apart: it is not drawn for ever.
    let hung = PictureWindow::open(app, "design-pictures-hung")?;
    match hung.picture(&shot("hung", false)?).await {
        Err(Missed::NotDrawn("no answer")) => {}
        other => return Err(format!("a hung page gave {:?}", other.map(|png| png.len()))),
    }
    drop(hung);
    // A page that leaves by itself is told apart, and the window opened after it
    // draws the next page.
    for (number, page) in ["reloads", "leaves"].into_iter().enumerate() {
        let leaving = PictureWindow::open(app, &format!("design-pictures-{number}"))?;
        match leaving.picture(&shot(page, false)?).await {
            Err(Missed::NotDrawn("left")) => {}
            other => return Err(format!("{page} gave {:?}", other.map(|png| png.len()))),
        }
        drop(leaving);
        PictureWindow::open(app, &format!("design-pictures-after-{number}"))?
            .picture(&shot("page", false)?)
            .await
            .map_err(|missed| format!("after {page}: {missed}"))?;
    }
    let good = GOOD.map(|(name, _)| (name, &[] as &[DesignFaultKind]));
    for (name, expected) in BROKEN
        .map(|(name, _, kinds)| (name, kinds))
        .into_iter()
        .chain(good)
    {
        let looked = window
            .look(&shot(name, false)?)
            .await
            .map_err(|missed| format!("{name}: {missed}"))?;
        let faults = design_faults(DrawnPage {
            page: name,
            width: 400,
            base: &format!("{base}/"),
            report: &looked.report,
            one_color: looked.one_color,
            not_found: &[],
            awaited: &[],
        });
        let kinds: Vec<_> = faults.iter().map(|fault| fault.kind).collect();
        if kinds != expected {
            return Err(format!("{name}: {faults:?} from {}", looked.report));
        }
    }
    // Never a window a person has to deal with.
    let shown = app
        .get_webview_window("design-pictures-test")
        .ok_or("the window is gone")?;
    if shown.is_focused().map_err(|error| error.to_string())? {
        return Err("the picture window took the focus".into());
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(format!("{} checks failed, listed above", failures.len()))
    }
}

fn plain(base: &str, path: &str) -> Result<Shot, String> {
    Ok(Shot {
        url: Url::parse(&format!("{base}/{path}")).map_err(|error| error.to_string())?,
        viewport: (400, 300),
        width: 200,
        dark: false,
        read: None,
    })
}

/// A tall screen is pictured whole, however small the monitor is.
async fn tall(app: &tauri::AppHandle, base: &str) -> Result<(), String> {
    // Says what the picture below is taller than.
    if let Ok(Some(monitor)) = app.primary_monitor() {
        println!("the screen is {:?}", monitor.size());
    }
    let window = PictureWindow::open(app, "design-pictures-tall")?;
    let shot = Shot {
        viewport: (390, 844),
        width: 800,
        ..plain(base, "tall")?
    };
    let png = window
        .picture(&shot)
        .await
        .map_err(|missed| format!("tall: {missed}"))?;
    let (width, height, pixels) = decode(&png)?;
    // 800 * 844 / 390, as the engine rounds it.
    if width.abs_diff(800) > 2 || height.abs_diff(1731) > 2 {
        return Err(format!("tall: {width}x{height}"));
    }
    let at = (((height - 20) * width + 400) * 4) as usize;
    match pixels.get(at..at + 3) {
        Some([red, green, _]) if *red > 180 && *green < 80 => Ok(()),
        foot => Err(format!("tall: the foot is {foot:?}")),
    }
}

/// A page that hangs or reloads after its picture is not charged to the next page.
async fn left_over(app: &tauri::AppHandle, base: &str) -> Result<(), String> {
    for (number, page) in ["hangs-later", "reloads-later"].into_iter().enumerate() {
        let window = PictureWindow::open(app, &format!("design-pictures-left-{number}"))?;
        window
            .picture(&plain(base, page)?)
            .await
            .map_err(|missed| format!("{page}: {missed}"))?;
        tokio::time::sleep(Duration::from_secs(5)).await;
        if let Err(Missed::NotDrawn(stage)) = window.picture(&plain(base, "page")?).await {
            return Err(format!(
                "after {page}, the next page is said to be: {stage}"
            ));
        }
        drop(window);
        PictureWindow::open(app, &format!("design-pictures-fresh-{number}"))?
            .picture(&plain(base, "page")?)
            .await
            .map_err(|missed| format!("a new window after {page}: {missed}"))?;
    }
    Ok(())
}

/// A frame made by a page offers no more than the page.
async fn frames(app: &tauri::AppHandle, base: &str) -> Result<(), String> {
    let window = PictureWindow::open(app, "design-pictures-frames")?;
    let looked = window
        .look(&plain(base, "frames")?)
        .await
        .map_err(|missed| format!("frames: {missed}"))?;
    if looked.report.contains("WebRTC") {
        return Err(format!("frames: {}", looked.report));
    }
    Ok(())
}

/// A window opened after another starts with nothing stored, also while a second one
/// is open.
async fn clean(app: &tauri::AppHandle, base: &str) -> Result<(), String> {
    let beside = PictureWindow::open(app, "design-pictures-beside")?;
    beside
        .picture(&plain(base, "page")?)
        .await
        .map_err(|missed| format!("beside: {missed}"))?;
    let first = PictureWindow::open(app, "design-pictures-keeps")?;
    first
        .picture(&plain(base, "keeps")?)
        .await
        .map_err(|missed| format!("keeps: {missed}"))?;
    drop(first);
    let next = PictureWindow::open(app, "design-pictures-finds")?;
    let looked = next
        .look(&plain(base, "finds")?)
        .await
        .map_err(|missed| format!("finds: {missed}"))?;
    if looked.report.contains("cookie") {
        return Err("a new window found the cookie of the one before".into());
    }
    Ok(())
}

/// The picture as 8-bit RGBA.
fn decode(png: &[u8]) -> Result<(u32, u32, Vec<u8>), String> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(png));
    decoder.set_transformations(
        png::Transformations::normalize_to_color8() | png::Transformations::ALPHA,
    );
    let mut reader = decoder.read_info().map_err(|error| error.to_string())?;
    let mut pixels = vec![0; reader.output_buffer_size().ok_or("too large")?];
    let info = reader
        .next_frame(&mut pixels)
        .map_err(|error| error.to_string())?;
    Ok((info.width, info.height, pixels))
}

/// A loopback server: the page, the unfinished one, and an image that never comes.
fn serve() -> String {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0));
    let Ok(listener) = listener else {
        return String::new();
    };
    let base = listener
        .local_addr()
        .map(|address| format!("http://{address}"))
        .unwrap_or_default();
    // One thread for each connection: one opened ahead of need stalls no other.
    std::thread::spawn(move || {
        for mut stream in listener.incoming().filter_map(Result::ok) {
            std::thread::spawn(move || {
                let mut head = [0; 2048];
                let read = stream.read(&mut head).unwrap_or(0);
                let head = String::from_utf8_lossy(&head[..read]);
                let path = head.split_whitespace().nth(1);
                if path == Some("/gone.png") {
                    let _ = write!(
                        stream,
                        "HTTP/1.1 404 Not Found\r\nConnection: close\r\nContent-Length: 0\r\n\r\n"
                    );
                    return;
                }
                let broken = BROKEN.map(|(name, page, _)| (name, page));
                let listed = path.and_then(|path| {
                    broken
                        .iter()
                        .chain(&GOOD)
                        .find(|(name, _)| path.strip_prefix('/') == Some(name))
                });
                let body = match path {
                    Some("/page") => PAGE,
                    Some("/unfinished") => UNFINISHED,
                    Some("/hung") => HUNG,
                    Some("/reloads") => RELOADS,
                    Some("/leaves") => LEAVES,
                    Some("/tall") => TALL,
                    Some("/hangs-later") => HANGS_LATER,
                    Some("/reloads-later") => RELOADS_LATER,
                    Some("/frames") => FRAMES,
                    Some("/keeps") => KEEPS,
                    Some("/finds") => FINDS,
                    Some("/never") => {
                        // Held open: the file never comes.
                        loop {
                            std::thread::park();
                        }
                    }
                    _ => listed.map_or("", |(_, page)| page),
                };
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nConnection: close\r\n\
                 Content-Security-Policy: default-src 'self' 'unsafe-inline' data:\r\n\
                 Content-Length: {}\r\n\r\n{body}",
                    body.len()
                );
            });
        }
    });
    base
}
