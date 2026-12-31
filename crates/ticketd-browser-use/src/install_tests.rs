#![allow(clippy::unwrap_used, clippy::panic)] // Disposable servers and archives.

use std::{
    io::{BufRead, BufReader, Cursor},
    net::TcpListener,
    sync::atomic::AtomicUsize,
};

use flate2::{Compression, write::GzEncoder};
use zip::{ZipWriter, write::SimpleFileOptions};

use super::*;

const SHELL: &str = "chrome-headless-shell-win64";

#[derive(Clone, Copy, PartialEq)]
enum Serves {
    All,
    /// Half of the body, then the connection ends.
    Half,
    /// Half of the body, then nothing.
    Silence,
    Refusal,
}

struct Server {
    url: String,
    serves: Arc<Mutex<Serves>>,
    asked: Arc<AtomicUsize>,
}

fn server(driver: Vec<u8>, browser: Vec<u8>) -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let serves = Arc::new(Mutex::new(Serves::All));
    let asked = Arc::new(AtomicUsize::new(0));
    let (how, count) = (Arc::clone(&serves), Arc::clone(&asked));
    thread::spawn(move || {
        let mut held = Vec::new();
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
            let request = lines.next().unwrap().unwrap();
            for line in lines {
                if line.unwrap().is_empty() {
                    break;
                }
            }
            count.fetch_add(1, Ordering::SeqCst);
            let body = if request.contains("/driver") {
                &driver
            } else {
                &browser
            };
            let how = *how.lock().unwrap();
            let status = if how == Serves::Refusal {
                "404 Not Found"
            } else {
                "200 OK"
            };
            let length = body.len();
            let send = if how == Serves::All {
                length
            } else {
                length / 2
            };
            // A cancelled download closes its end at any time.
            let _ = write!(
                stream,
                "HTTP/1.1 {status}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n"
            )
            .and_then(|()| stream.write_all(&body[..send]));
            if how == Serves::Silence {
                held.push(stream);
            }
        }
    });
    Server { url, serves, asked }
}

fn sha256(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

/// An archive entry: name, content, and where it points when it is a link.
type Entry<'a> = (&'a str, &'a str, Option<&'a str>);

fn tgz(entries: &[Entry]) -> Vec<u8> {
    let mut archive = tar::Builder::new(GzEncoder::new(Vec::new(), Compression::fast()));
    for (name, content, link) in entries {
        let mut header = tar::Header::new_gnu();
        // Written directly: the builder refuses names that leave the folder.
        header.as_mut_bytes()[..name.len()].copy_from_slice(name.as_bytes());
        header.set_mode(0o644);
        if let Some(link) = link {
            header.set_entry_type(tar::EntryType::Symlink);
            header.set_link_name(link).unwrap();
        }
        header.set_size(content.len() as u64);
        header.set_cksum();
        archive.append(&header, content.as_bytes()).unwrap();
    }
    archive.into_inner().unwrap().finish().unwrap()
}

fn zipped(entries: &[Entry]) -> Vec<u8> {
    let mut archive = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default();
    for (name, content, link) in entries {
        if let Some(link) = link {
            archive.add_symlink(*name, *link, options).unwrap();
        } else {
            archive.start_file(*name, options).unwrap();
            archive.write_all(content.as_bytes()).unwrap();
        }
    }
    archive.finish().unwrap().into_inner()
}

const DRIVER_FILES: [Entry; 3] = [
    ("package/bin/agent-browser.exe", "driver", None),
    ("package/package.json", "{}", None),
    ("package/README.md", "read me", None),
];

fn browser_files() -> Vec<Entry<'static>> {
    vec![
        (
            "chrome-headless-shell-win64/chrome-headless-shell.exe",
            "browser",
            None,
        ),
        ("chrome-headless-shell-win64/locales/en.pak", "words", None),
    ]
}

/// A server with two made-up archives, and the pair that is pinned to them.
fn made_up(driver: &[Entry], browser: &[Entry]) -> (Server, impl Fn() -> Pair + use<>) {
    let (driver, browser) = (tgz(driver), zipped(browser));
    let files: String = [
        ("agent-browser/agent-browser.exe", "driver"),
        ("agent-browser/README.md", "read me"),
        (
            "agent-browser/LICENSE",
            std::str::from_utf8(DRIVER_LICENCE).unwrap(),
        ),
        (
            "chrome-headless-shell-win64/chrome-headless-shell.exe",
            "browser",
        ),
        ("chrome-headless-shell-win64/locales/en.pak", "words"),
    ]
    .iter()
    .map(|(path, content)| format!("{} {} {path}\n", sha256(content.as_bytes()), content.len()))
    .collect();
    let server = server(driver.clone(), browser.clone());
    let url = server.url.clone();
    let part = move |maker, name: &str, bytes: &[u8]| Part {
        maker,
        url: format!("{url}/{name}"),
        sha256: sha256(bytes),
        size: bytes.len() as u64,
    };
    let pair = move || Pair {
        name: "agent-browser-new",
        files: files.clone(),
        pinned: false,
        driver: part("npm", "driver", &driver),
        browser: part("Google", "browser", &browser),
    };
    (server, pair)
}

fn good() -> (Server, impl Fn() -> Pair + use<>) {
    made_up(&DRIVER_FILES, &browser_files())
}

fn wait(install: &Install, until: impl Fn(&InstallState) -> bool) -> InstallState {
    let state = install.state();
    let started = Instant::now();
    loop {
        let now = state.borrow().clone();
        if until(&now) {
            return now;
        }
        assert!(started.elapsed() < Duration::from_secs(600), "{now:?}");
        thread::sleep(Duration::from_millis(5));
    }
}

fn outcome(install: &Install) -> InstallState {
    wait(install, |state| {
        matches!(state, InstallState::Ready | InstallState::Failed { .. })
    })
}

fn why(install: &Install) -> String {
    match outcome(install) {
        InstallState::Failed { why } => why,
        state => panic!("{state:?}"),
    }
}

fn names(root: &Path) -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(root)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| name != "lock")
        .collect();
    names.sort();
    names
}

/// Waits for the start-up work, so that it can't meet what a test does next.
fn started(root: &Path, pair: Pair) -> Install {
    let install = Install::of(root, pair);
    let begun = Instant::now();
    while install.inner.work().running {
        assert!(begun.elapsed() < Duration::from_secs(10));
        thread::sleep(Duration::from_millis(5));
    }
    install
}

#[test]
fn an_installed_pair_holds_the_licence_texts() {
    let driver = format!(
        "\n{} {} agent-browser/LICENSE\n",
        sha256(DRIVER_LICENCE),
        DRIVER_LICENCE.len()
    );
    assert!(PINS.contains(&driver), "{driver}");
    for name in ["LICENSE.headless_shell", "ABOUT"] {
        let line = format!(" chrome-headless-shell-win64/{name}\n");
        assert!(PINS.contains(&line), "{name}");
    }
}

#[test]
fn it_arrives_once_also_when_two_ask() {
    let (server, pair) = good();
    let root = tempfile::tempdir().unwrap();
    let install = started(root.path(), pair());
    assert_eq!(*install.state().borrow(), InstallState::Missing);

    install.fetch();
    install.clone().fetch();
    assert_eq!(outcome(&install), InstallState::Ready);

    let readme = install.folder().join("agent-browser/README.md");
    assert_eq!(fs::read_to_string(readme).unwrap(), "read me");
    let licence = install.folder().join("agent-browser/LICENSE");
    assert_eq!(fs::read(licence).unwrap(), DRIVER_LICENCE);
    assert!(!install.folder().join("package.json").exists());
    assert_eq!(names(root.path()), ["agent-browser-new"]);
    install.fetch();
    let again = started(root.path(), pair());
    assert_eq!(*again.state().borrow(), InstallState::Ready);
    again.fetch();
    assert_eq!(server.asked.load(Ordering::SeqCst), 2);
}

#[test]
fn a_bad_answer_leaves_nothing_and_trying_again_works() {
    let (server, pair) = good();
    let root = tempfile::tempdir().unwrap();
    let mut wrong = pair();
    wrong.browser.sha256 = sha256(b"another");
    let install = started(root.path(), wrong);
    install.fetch();
    assert_eq!(
        why(&install),
        "What Google sent isn't the expected file. Try again later."
    );
    assert!(names(root.path()).is_empty());

    let install = started(root.path(), pair());
    for (serves, said) in [
        (Serves::Half, "ticketd couldn't connect to npm."),
        (Serves::Refusal, "npm refused the download."),
    ] {
        *server.serves.lock().unwrap() = serves;
        install.fetch();
        let why = why(&install);
        assert!(why.starts_with(said), "{why}");
        assert!(names(root.path()).is_empty());
    }
    *server.serves.lock().unwrap() = Serves::All;
    install.fetch();
    assert_eq!(outcome(&install), InstallState::Ready);
}

#[test]
fn cancelling_ends_a_download_and_an_unpacking_at_once() {
    let (server, pair) = good();
    let root = tempfile::tempdir().unwrap();
    let install = started(root.path(), pair());
    *server.serves.lock().unwrap() = Serves::Silence;
    install.fetch();
    while server.asked.load(Ordering::SeqCst) == 0 {
        thread::sleep(Duration::from_millis(5));
    }
    let asked = Instant::now();
    install.cancel();
    assert_eq!(why(&install), CANCELLED);
    assert!(asked.elapsed() < Duration::from_secs(2));
    assert!(names(root.path()).is_empty());

    *server.serves.lock().unwrap() = Serves::All;
    let other = install.clone();
    *install.inner.at_unpack.lock().unwrap() = Some(Box::new(move || other.cancel()));
    install.fetch();
    assert_eq!(why(&install), CANCELLED);
    assert!(names(root.path()).is_empty());

    install.fetch();
    assert_eq!(outcome(&install), InstallState::Ready);
}

#[test]
fn only_the_pinned_names_are_unpacked() {
    let link = Some("elsewhere");
    let extra = |entry: Entry<'static>| {
        let mut files = browser_files();
        files.push(entry);
        (DRIVER_FILES.to_vec(), files)
    };
    let driver = |entry: Entry<'static>| {
        let mut files = DRIVER_FILES.to_vec();
        files.push(entry);
        (files, browser_files())
    };
    for (driver, browser) in [
        extra(("chrome-headless-shell-win64/../../escaped", "x", None)),
        extra(("../escaped", "x", None)),
        extra(("chrome-headless-shell-win64/version.dll", "x", None)),
        extra(("chrome-headless-shell-win64/link", "", link)),
        driver(("package/../../escaped", "x", None)),
        driver(("package/bin/other.exe", "x", None)),
        driver(("package/README.md", "", link)),
        // More bytes than the pinned file has.
        (
            vec![("package/bin/agent-browser.exe", "driver and more", None)],
            browser_files(),
        ),
    ] {
        let (_server, pair) = made_up(&driver, &browser);
        let outer = tempfile::tempdir().unwrap();
        let root = outer.path().join("root");
        let install = started(&root, pair());
        install.fetch();
        assert!(why(&install).contains("isn't the expected file"));
        assert!(names(&root).is_empty());
        assert_eq!(names(outer.path()), ["root"]);
    }
}

#[test]
fn a_damaged_pair_and_an_extra_library_are_fetched_again() {
    let (server, pair) = good();
    let root = tempfile::tempdir().unwrap();
    let install = started(root.path(), pair());
    install.fetch();
    assert_eq!(outcome(&install), InstallState::Ready);
    let shell = install.folder().join(SHELL);
    fs::write(shell.join("debug.log"), "the browser wrote this").unwrap();
    assert!(install.inner.check().is_ok());

    for (file, content) in [("locales/en.pak", "w0rds"), ("version.dll", "planted")] {
        fs::write(shell.join(file), content).unwrap();
        assert!(matches!(install.inner.check(), Err(ProgramsError::Changed)));
        let next = started(root.path(), pair());
        assert_eq!(*next.state().borrow(), InstallState::Missing);
        assert!(names(root.path()).is_empty());
        next.fetch();
        assert_eq!(outcome(&next), InstallState::Ready);
        assert!(!shell.join("version.dll").exists());
    }
    assert_eq!(server.asked.load(Ordering::SeqCst), 6);
}

#[test]
fn a_removed_driver_is_noticed_and_fetched_again_without_a_restart() {
    let (server, pair) = good();
    let root = tempfile::tempdir().unwrap();
    let install = started(root.path(), pair());
    install.fetch();
    assert_eq!(outcome(&install), InstallState::Ready);
    let driver = install.folder().join("agent-browser/agent-browser.exe");
    let source = Source::Install(install.clone());

    fs::remove_file(&driver).unwrap();
    assert!(matches!(source.state(), InstallState::Failed { .. }));
    // Whoever follows the download hears it too.
    assert!(matches!(
        *install.state().borrow(),
        InstallState::Failed { .. }
    ));
    install.fetch();
    assert_eq!(outcome(&install), InstallState::Ready);

    // Also when nobody noticed before.
    fs::remove_file(&driver).unwrap();
    install.fetch();
    let began = Instant::now();
    while server.asked.load(Ordering::SeqCst) < 6
        || *install.state().borrow() != InstallState::Ready
    {
        assert!(began.elapsed() < Duration::from_secs(60));
        thread::sleep(Duration::from_millis(5));
    }
    assert!(driver.is_file());
}

#[test]
fn trying_again_replaces_what_cannot_be_read_and_says_who_holds_it() {
    use std::os::windows::fs::OpenOptionsExt;

    let (_server, pair) = good();
    let root = tempfile::tempdir().unwrap();
    let install = started(root.path(), pair());
    install.fetch();
    assert_eq!(outcome(&install), InstallState::Ready);
    let words = install.folder().join(SHELL).join("locales/en.pak");

    // A folder where a file belongs can't be read, and nor can a file in the pair folder's place.
    fs::remove_file(&words).unwrap();
    fs::create_dir(&words).unwrap();
    let next = started(root.path(), pair());
    next.fetch();
    assert_eq!(outcome(&next), InstallState::Ready);
    fs::remove_dir_all(next.folder()).unwrap();
    fs::write(next.folder(), "in the way").unwrap();
    let next = started(root.path(), pair());
    next.fetch();
    assert_eq!(outcome(&next), InstallState::Ready);

    // Held so that nobody else may read or delete it.
    let held = File::options().read(true).share_mode(0).open(&words);
    let held = held.unwrap();
    let next = started(root.path(), pair());
    next.fetch();
    assert_eq!(why(&next), HELD);
    drop(held);
    next.fetch();
    assert_eq!(outcome(&next), InstallState::Ready);
}

#[test]
fn a_start_never_removes_what_it_cannot_read() {
    let (_server, pair) = good();
    let root = tempfile::tempdir().unwrap();
    let install = started(root.path(), pair());
    install.fetch();
    assert_eq!(outcome(&install), InstallState::Ready);
    let words = install.folder().join(SHELL).join("locales/en.pak");
    // A folder where a file belongs can't be read.
    fs::remove_file(&words).unwrap();
    fs::create_dir(&words).unwrap();

    let next = started(root.path(), pair());
    next.resume();
    assert!(matches!(outcome(&next), InstallState::Failed { .. }));
    assert!(words.is_dir());
    assert!(
        next.folder()
            .join("agent-browser/agent-browser.exe")
            .is_file()
    );
    next.fetch();
    assert_eq!(outcome(&next), InstallState::Ready);
}

#[test]
fn a_complete_pair_is_ready_also_when_the_switch_went_off_while_it_was_read() {
    let (_server, pair) = good();
    let root = tempfile::tempdir().unwrap();
    let install = started(root.path(), pair());
    install.fetch();
    assert_eq!(outcome(&install), InstallState::Ready);
    // As at a start: still reading, asked to fetch, and the request taken back.
    install.inner.state.send_replace(InstallState::Checking);
    install.inner.work().pending = Some(Cancel::default());
    install.cancel();
    install.inner.start();
    assert_eq!(*install.state().borrow(), InstallState::Ready);
}

#[test]
fn what_an_earlier_run_left_and_older_pairs_go() {
    let (_server, pair) = good();
    let root = tempfile::tempdir().unwrap();
    for folder in [
        "agent-browser-old",
        "agent-browser-new/agent-browser",
        "other",
    ] {
        fs::create_dir_all(root.path().join(folder)).unwrap();
    }
    fs::write(root.path().join("download-1"), "half").unwrap();

    let install = started(root.path(), pair());
    // The old pair stays until the new one is ready.
    assert_eq!(names(root.path()), ["agent-browser-old", "other"]);
    install.fetch();
    assert_eq!(outcome(&install), InstallState::Ready);
    assert_eq!(names(root.path()), ["agent-browser-new", "other"]);
}

#[test]
#[ignore = "fetches about 140 MB from npm and Google"]
fn the_real_pair_arrives() {
    let root = tempfile::tempdir().unwrap();
    let install = Install::new(root.path());
    let began = Instant::now();
    install.fetch();
    // The addresses, sizes and hashes of a release. Only a test build would also allow plain HTTP.
    assert_eq!(outcome(&install), InstallState::Ready);
    eprintln!("fetched and checked in {:?}", began.elapsed());
}
