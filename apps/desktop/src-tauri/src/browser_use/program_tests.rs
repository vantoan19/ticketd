#![allow(clippy::unwrap_used)]

use std::fs;

use ticketd_browser_use::Install;

use super::*;

fn browsers(data: &Path, programs: Source) -> AgentBrowsers {
    let sites = Sites::load(data);
    AgentBrowsers {
        jobs: BrowserJobs::start(Setup {
            programs: Some(programs.clone()),
            launcher: "no-launcher-here".into(),
            folder: data.join("jobs"),
            allowed: sites.subscribe(),
            never: None,
            is_locked: Box::new(|| false),
        }),
        sites,
        viewers: Mutex::default(),
        handed_back: tokio::sync::Mutex::default(),
        programs: Some(programs),
        turning: Mutex::default(),
    }
}

#[tokio::test]
async fn turning_the_switch_on_fetches_the_browser_and_on_again_retries() {
    let data = tempfile::tempdir().unwrap();
    // Nothing can be written below a file, so a fetch fails before it asks anybody for anything.
    let file = data.path().join("file");
    fs::write(&file, "").unwrap();
    let install = Install::new(&file.join("browser"));
    let browsers = browsers(data.path(), Source::Install(install.clone()));
    let mut state = install.state();
    let failed = |state: &InstallState| matches!(state, InstallState::Failed { .. });

    browsers.turn(false, async {}).await.unwrap();
    assert_eq!(*state.borrow(), InstallState::Missing);

    for _ in 0..2 {
        state.borrow_and_update();
        browsers.turn(true, async {}).await.unwrap();
        // A new attempt: the state has moved since the switch was turned.
        state.changed().await.unwrap();
        state.wait_for(failed).await.unwrap();
    }
}

#[tokio::test]
async fn off_pressed_while_on_still_waits_stays_off() {
    let data = tempfile::tempdir().unwrap();
    let browsers = browsers(data.path(), Source::Folder(data.path().to_owned()));
    let off = async { browsers.turn(false, async {}).await.unwrap() };
    browsers.turn(true, off).await.unwrap();
    assert!(!browsers.sites.now().on);
    // A later "on" counts again.
    browsers.turn(true, async {}).await.unwrap();
    assert!(browsers.sites.now().on);
}

#[test]
fn agents_hear_of_the_browser_only_while_it_is_on_and_ready() {
    let data = tempfile::tempdir().unwrap();
    let programs = Source::Folder(data.path().to_owned());
    let on = Allowed {
        on: true,
        sites: Vec::new(),
    };
    let state = |programs| AgentBrowserSettings::new(programs, &on).program.state;
    assert!(!offered(&on, Some(&programs)));
    assert!(matches!(
        state(Some(&programs)),
        InstallState::Failed { .. }
    ));

    for name in [
        "agent-browser/agent-browser.exe",
        "chrome-headless-shell-win64/chrome-headless-shell.exe",
    ] {
        let path = data.path().join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "").unwrap();
    }
    assert!(offered(&on, Some(&programs)));
    assert_eq!(state(Some(&programs)), InstallState::Ready);
    assert!(!offered(&Allowed::default(), Some(&programs)));
    // A release: nothing to offer, whatever the file of the settings says.
    assert!(!offered(&on, None));
    assert!(!AgentBrowserSettings::new(None, &on).available);
}
