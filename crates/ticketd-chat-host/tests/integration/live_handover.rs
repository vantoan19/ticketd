//! Live handoff and Harness switch checks through the real Chat host and the installed
//! harness CLIs.
//!
//! These contact real harnesses, sign in with whoever is signed in and spend model
//! quota, so every test is ignored and needs the owner's word before it runs. Each uses
//! a temporary Workspace and a throwaway Git folder. They print states and counts,
//! never message text or paths. A usage limit cannot be forced: only simulated tests
//! cover one.
//!
//! The signed-out tests need the destination given an empty home of its own in the
//! environment (`CODEX_HOME`, `CLAUDE_CONFIG_DIR`, `GEMINI_HOME`), and they stop before
//! spending anything if it still reports being signed in. Claude Code needs
//! `TICKETD_LIVE_BRIDGE_DIR`, as for the steering checks.
#![allow(clippy::unwrap_used, clippy::panic, clippy::print_stdout)] // test setup and assertions

use std::{
    cell::Cell,
    fs,
    path::Path,
    process::{Command, Stdio},
    sync::Arc,
    time::{Duration, Instant},
};

use ticketd_chat_host::{
    Activity, ChatHost, ChatView, Inspection, LoginState, SendMode, StartSettings, with_advice,
};
use ticketd_core::{
    AgentChanges, AgentHarness, BeginHandover, BriefEdit, Chat, ChatHandover, ChatRole,
    ChatTurnState, HandoverPhase, HandoverTiming, HandoverTo, HandoverWait, RunsWith, Workspace,
};

use crate::live::{adapter, messages, setup, turns, wait_for, work_folder, workspace_file};
use crate::settle::{hold, sent_with, write_message};

const ANSWER: Duration = Duration::from_secs(240);
const SLEEP_SECONDS: u64 = 120;
const OK: &str = "Reply with exactly OK. Use no tools.";

struct Live {
    temp: tempfile::TempDir,
    host: ChatHost,
    chat: Chat,
}

fn word(prefix: &str) -> String {
    format!(
        "{prefix}-{}",
        &uuid::Uuid::new_v4().simple().to_string()[..8]
    )
}

fn only(word: &str) -> String {
    format!("Reply with exactly the word {word} and nothing else. Use no tools.")
}

impl Live {
    fn new(harnesses: &[&str]) -> Self {
        let temp = tempfile::tempdir().unwrap();
        let (host, chat) = setup(harnesses, temp.path());
        host.set_addressing(with_advice(Arc::new(|core, chat, message| {
            core.address_chat_input(chat, message)
                .map_err(|error| error.to_string())
        })));
        throwaway_git(&work_folder(temp.path()));
        Self { temp, host, chat }
    }

    fn core(&self) -> Workspace {
        Workspace::open(workspace_file(self.temp.path())).unwrap()
    }

    fn harness(&self) -> String {
        self.core().chat(&self.chat.id).unwrap().harness
    }

    fn session(&self) -> Option<String> {
        self.core().chat(&self.chat.id).unwrap().native_session_id
    }

    fn agent(&self, name: &str, harness: &str) -> String {
        self.core()
            .create_agent(AgentChanges {
                name: Some(name.to_owned()),
                runs_with: Some(RunsWith {
                    harness: AgentHarness::try_from(harness.to_owned()).unwrap(),
                    model: None,
                }),
                ..AgentChanges::default()
            })
            .unwrap()
            .agent
            .id
    }

    fn owner(&self) -> Option<String> {
        let owner = self.core().chat_owner(&self.chat.id).unwrap();
        owner.agent.map(|agent| agent.id)
    }

    /// Waits for `count` Turns, all over.
    async fn settled(&self, count: usize) -> ChatView {
        wait_for(&self.host, &self.chat, "the answer", ANSWER, |view| {
            let all = turns(view);
            all.len() >= count
                && all.iter().all(|turn| turn.state != ChatTurnState::Active)
                && view.live.activity == Activity::Idle
        })
        .await
    }

    async fn turn_count(&self) -> usize {
        let (view, _) = self.host.attach(&self.chat.id).await.unwrap();
        turns(&view).len()
    }

    /// The last answer in the Chat. Never print it.
    fn last_answer(view: &ChatView) -> String {
        messages(view, ChatRole::Assistant)
            .last()
            .map(|message| message.text.clone())
            .unwrap_or_default()
    }

    /// Some Harnesses report a used up quota as an answer. Nothing below is proven then.
    fn answered(view: &ChatView) -> String {
        let answer = Self::last_answer(view);
        assert!(
            !answer.to_lowercase().contains("quota reached"),
            "the Harness has no quota left: this run proves nothing about it"
        );
        answer
    }

    async fn ask(&self, text: &str) -> String {
        let before = self.turn_count().await;
        self.host
            .send(&self.chat.id, None, text, SendMode::Auto)
            .await
            .unwrap();
        Self::answered(&self.settled(before + 1).await)
    }

    /// Held with no message yet, so the checks can look at it before one is sent.
    async fn begin(&self, to: HandoverTo, timing: HandoverTiming) -> String {
        let begin = BeginHandover {
            cancel_restart: None,
            request_id: uuid::Uuid::new_v4().to_string(),
            chat_id: self.chat.id.clone(),
            to,
            timing,
        };
        hold(&self.host, &workspace_file(self.temp.path()), begin)
            .await
            .id
    }

    async fn handover_until(
        &self,
        id: &str,
        what: &str,
        limit: Duration,
        done: impl Fn(&ChatHandover) -> bool,
    ) -> ChatHandover {
        let started = Instant::now();
        loop {
            let row = self.core().chat_handover(id).unwrap();
            if done(&row) {
                return row;
            }
            assert!(
                started.elapsed() < limit,
                "timed out waiting for {what}, in {:?}",
                row.phase
            );
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    }

    /// Sends a message to the next one as the window does. The host takes every step.
    async fn send_over(&self, to: HandoverTo, text: &str) -> String {
        let begin = BeginHandover {
            cancel_restart: None,
            request_id: uuid::Uuid::new_v4().to_string(),
            chat_id: self.chat.id.clone(),
            to,
            timing: HandoverTiming::AfterTurn,
        };
        let sent = self.host.send_handover(sent_with(begin, text)).await;
        sent.unwrap().id
    }

    async fn reviewing(&self, id: &str) {
        self.handover_until(id, "the review", Duration::from_secs(90), |row| {
            row.phase == HandoverPhase::Review
        })
        .await;
    }

    async fn send_review(&self, id: &str, text: &str) {
        write_message(&workspace_file(self.temp.path()), id, text);
        self.host.start_handover(id).await.unwrap();
    }

    /// Continues, waits for the destination to accept and answer, and returns its answer.
    async fn carry_over(&self, id: &str, text: &str) -> String {
        let before = self.turn_count().await;
        self.send_review(id, text).await;
        let saw_starting = Cell::new(false);
        self.handover_until(id, "the destination to accept", ANSWER, |row| {
            if row.phase == HandoverPhase::Starting {
                saw_starting.set(true);
            }
            if let Some(reason) = row.refusal.as_deref() {
                let category = refusal_category(reason);
                panic!(
                    "the destination refused: phase={:?} wait={:?} observed_starting={} category={category}",
                    row.phase,
                    row.waits,
                    saw_starting.get()
                );
            }
            row.phase == HandoverPhase::Accepted
        })
        .await;
        Self::answered(&self.settled(before + 1).await)
    }

    async fn idle_handover(&self, to: HandoverTo, text: &str) -> String {
        let id = self.begin(to, HandoverTiming::Now).await;
        self.reviewing(&id).await;
        self.carry_over(&id, text).await
    }
}

// Never include provider text, account data, message text, or paths in this diagnostic.
fn refusal_category(reason: &str) -> &'static str {
    if reason.starts_with("The system Codex login changed or could not be verified.") {
        return "system-codex-account-verification";
    }
    if reason.starts_with("Ticketd could not confirm the approved system Codex login.") {
        return "system-codex-account-review-required";
    }
    let Some((_, startup)) = reason.split_once(" couldn't start: ") else {
        return "other-hold-or-delivery-refusal";
    };
    match startup {
        message if message.starts_with("Codex refused initialize:") => "initialize-rejected",
        message if message.starts_with("Codex refused thread/start:") => "thread-start-rejected",
        message if message.starts_with("Codex app-server did not answer initialize ") => {
            "initialize-timeout"
        }
        message if message.starts_with("Codex app-server did not answer thread/start ") => {
            "thread-start-timeout"
        }
        "Codex app-server stopped during initialize" => "initialize-lost",
        "Codex app-server stopped during thread/start" => "thread-start-lost",
        "Codex answered thread/start without the expected thread" => "thread-start-missing-id",
        "ticketd could not send the message." => "host-dispatch-not-started",
        message if message.starts_with("Could not start ") => "codex-spawn-failed",
        _ => "other-startup-refusal",
    }
}

fn git(folder: &Path, arguments: &[&str]) -> String {
    let output = Command::new("git")
        .current_dir(folder)
        .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"])
        .args(arguments)
        .output()
        .unwrap();
    assert!(output.status.success(), "git {arguments:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// One committed file changed since, and one file Git does not track.
fn throwaway_git(folder: &Path) {
    git(folder, &["init", "--quiet"]);
    fs::write(folder.join("tracked.txt"), "committed\n").unwrap();
    git(folder, &["add", "tracked.txt"]);
    git(folder, &["commit", "--quiet", "-m", "start"]);
    fs::write(folder.join("tracked.txt"), "changed\n").unwrap();
    fs::write(folder.join("untracked.txt"), "untracked\n").unwrap();
}

fn git_state(folder: &Path) -> [String; 3] {
    [
        git(folder, &["rev-parse", "HEAD"]),
        fs::read_to_string(folder.join("tracked.txt")).unwrap(),
        fs::read_to_string(folder.join("untracked.txt")).unwrap(),
    ]
}

fn runs(pid: &str) -> bool {
    Command::new("kill")
        .args(["-0", pid])
        .stderr(Stdio::null())
        .status()
        .unwrap()
        .success()
}

/// Whether the harness says it is signed in, without naming the account.
async fn login(harness: &str, temp: &Path) -> Option<LoginState> {
    match adapter(harness, temp).inspect().await {
        Inspection::Installed { login, .. } => Some(login),
        _ => None,
    }
}

async fn handoff_while_a_command_runs(harness: &str) {
    let live = Live::new(&[harness]);
    let reviewer = live.agent("Reviewer", harness);
    let folder = work_folder(live.temp.path());
    let before = git_state(&folder);
    let permission = if harness == "claude-code" {
        "bypassPermissions"
    } else {
        "full-access"
    };
    live.host
        .start_with(
            &live.chat.id,
            StartSettings {
                permission: Some(permission.to_owned()),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    // It sleeps past the deadline below, so an ended command proves the Stop ended it.
    let prompt = format!(
        "Run the shell command `python3 -c \"import os, time; open('{}', 'w').write(str(os.getpid())); time.sleep({SLEEP_SECONDS})\"` \
         in the foreground (never in the background; give it a 300000 ms timeout) and wait for it to finish. Then reply DONE.",
        folder.join("command.pid").display()
    );
    live.host
        .send(&live.chat.id, None, &prompt, SendMode::Auto)
        .await
        .unwrap();
    let started = Instant::now();
    let pid = loop {
        let pid = fs::read_to_string(folder.join("command.pid")).unwrap_or_default();
        if !pid.is_empty() {
            break pid;
        }
        if started.elapsed() > ANSWER {
            let (view, _) = live.host.attach(&live.chat.id).await.unwrap();
            let states: Vec<_> = turns(&view).iter().map(|turn| turn.state).collect();
            panic!(
                "the command never started: Turns {states:?}, {:?}, {} questions wait",
                view.live.activity,
                view.live.interactions.len()
            );
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    };
    let command_started = Instant::now();
    assert!(runs(&pid));

    let to = HandoverTo {
        agent_id: Some(reviewer.clone()),
        ..HandoverTo::default()
    };
    let begun = Instant::now();
    let id = live.begin(to, HandoverTiming::Stop).await;
    let mut stopped_everything = false;
    loop {
        let row = live.core().chat_handover(&id).unwrap();
        if row.phase == HandoverPhase::Review {
            break;
        }
        // What the Harness cannot stop one by one, the person ends all at once.
        if !stopped_everything && begun.elapsed() > Duration::from_secs(30) {
            live.host
                .stop_handover_work(&live.chat.id, "all")
                .await
                .unwrap();
            stopped_everything = true;
        }
        assert!(
            command_started.elapsed() < Duration::from_secs(SLEEP_SECONDS - 30),
            "no review before the command would end by itself, in {:?}",
            row.phase
        );
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    assert!(!runs(&pid), "the command outlived the release");
    println!(
        "{harness}: review after {}s, Stop everything needed: {stopped_everything}",
        begun.elapsed().as_secs()
    );

    let reviewed = word("GO");
    let answer = live.carry_over(&id, &only(&reviewed)).await;
    assert!(
        answer.contains(&reviewed),
        "the destination did not have the word"
    );
    assert_eq!(live.owner(), Some(reviewer.clone()));
    let session = live.session();
    assert!(session.is_some());
    let next = word("NEXT");
    let answer = live.ask(&only(&next)).await;
    assert!(answer.contains(&next), "the next message was not answered");
    assert_eq!(live.owner(), Some(reviewer));
    assert_eq!(live.session(), session, "another session took the message");
    assert!(live.host.quit().await.is_empty());
    assert_eq!(git_state(&folder), before);
}

/// Takes every excerpt that says `marker` out of the review.
fn leave_out(live: &Live, id: &str, marker: &str) {
    let mut core = live.core();
    let removals: Vec<BriefEdit> = core
        .chat_handover_brief(id)
        .unwrap()
        .sections
        .into_iter()
        .filter(|section| section.body.contains(marker))
        .map(|section| BriefEdit::Remove { id: section.id })
        .collect();
    assert!(!removals.is_empty(), "the marker is in no excerpt");
    core.edit_chat_handover_brief(id, &removals).unwrap();
}

fn on(harness: &str) -> HandoverTo {
    HandoverTo {
        harness: Some(harness.to_owned()),
        ..HandoverTo::default()
    }
}

async fn switch_and_back(first: &str, second: &str) {
    let live = Live::new(&[first, second]);
    live.ask(OK).await;
    let marker = word("ZQ");
    live.ask(&format!(
        "Remember this code word for later: {marker}. {OK}"
    ))
    .await;
    let first_session = live.session();

    let away = live.begin(on(second), HandoverTiming::Now).await;
    live.reviewing(&away).await;
    leave_out(&live, &away, &marker);
    live.carry_over(&away, OK).await;
    assert_eq!(live.harness(), second);
    let second_session = live.session();

    live.idle_handover(on(first), OK).await;
    assert_eq!(live.harness(), first);
    let back_session = live.session();
    assert!(back_session.is_some());
    assert!(
        back_session != first_session,
        "the first session was resumed"
    );
    assert!(back_session != second_session);
    let answer = live
        .ask("Reply with every code word you have been given in this conversation, or NONE. Use no tools.")
        .await;
    assert!(!answer.is_empty());
    assert!(!answer.contains(&marker), "an excluded word came back");
    let turns = live.turn_count().await;
    println!("{first} to {second} and back: {turns} Turns");
    assert!(live.host.quit().await.is_empty());
}

async fn same_agent_other_harness(first: &str, second: &str) {
    let live = Live::new(&[first, second]);
    let builder = live.agent("Builder", first);
    live.ask(OK).await;
    let hand = |harness: Option<&str>| HandoverTo {
        agent_id: Some(builder.clone()),
        harness: harness.map(str::to_owned),
        ..HandoverTo::default()
    };
    live.idle_handover(hand(None), OK).await;
    let saved = live.core().agent(&builder).unwrap();
    for harness in [second, first] {
        let reviewed = word("GO");
        let answer = live
            .idle_handover(hand(Some(harness)), &only(&reviewed))
            .await;
        assert!(
            answer.contains(&reviewed),
            "{harness} did not have the word"
        );
        assert_eq!(live.harness(), harness);
        assert_eq!(live.owner(), Some(builder.clone()), "on {harness}");
        assert_eq!(live.core().agent(&builder).unwrap(), saved, "on {harness}");
    }
    println!("{first} to {second} and back: the Agent stayed");
    assert!(live.host.quit().await.is_empty());
}

/// Sent while a Turn runs, to another Agent on another Harness. Nobody clicks again: it
/// goes when that Turn has ended, and the next Agent answers the person's words.
async fn sent_during_a_turn(source: &str, destination: &str) {
    let live = Live::new(&[source, destination]);
    let reviewer = live.agent("Reviewer", destination);
    let begun = live.turn_count().await;
    let first = word("FIRST");
    let prompt = format!(
        "Write the numbers from 1 to 120, one per line. Then write the word {first}. Use no tools."
    );
    live.host
        .send(&live.chat.id, None, &prompt, SendMode::Auto)
        .await
        .unwrap();
    wait_for(
        &live.host,
        &live.chat,
        "the Turn to start",
        ANSWER,
        |view| turns(view).len() > begun,
    )
    .await;
    let to = HandoverTo {
        agent_id: Some(reviewer.clone()),
        ..HandoverTo::default()
    };
    let asked = word("GO");
    let id = live.send_over(to, &only(&asked)).await;
    let row = live.core().chat_handover(&id).unwrap();
    println!("{source}: sent in {:?}, waits {:?}", row.phase, row.waits);
    let row = live
        .handover_until(&id, "the destination to accept", ANSWER, |row| {
            row.phase == HandoverPhase::Accepted || row.waits.is_some()
        })
        .await;
    assert_eq!(row.waits, None, "it asked for a click");
    let view = live.settled(begun + 2).await;
    let all = messages(&view, ChatRole::Assistant);
    assert!(
        all.iter().any(|message| message.text.contains(&first)),
        "the first Turn was cut short"
    );
    assert!(
        Live::answered(&view).contains(&asked),
        "the destination did not answer the person's words"
    );
    assert_eq!(live.owner(), Some(reviewer));
    assert!(live.host.quit().await.is_empty());
}

async fn a_signed_out_destination_gives_the_chat_back(source: &str, destination: &str) {
    let live = Live::new(&[source, destination]);
    let readiness = login(destination, live.temp.path()).await;
    // Before anything is spent: the empty home must really have signed it out.
    assert!(
        readiness != Some(LoginState::SignedIn),
        "{destination} is still signed in; give it an empty home"
    );
    println!("{destination} readiness check: {readiness:?}");
    live.ask(OK).await;
    let turns = live.turn_count().await;
    let id = live.send_over(on(destination), OK).await;
    let row = live
        .handover_until(&id, "the sign-in to be asked for", ANSWER, |row| {
            row.phase == HandoverPhase::Accepted || row.waits.is_some()
        })
        .await;
    assert_eq!(row.waits, Some(HandoverWait::SignIn), "{:?}", row.phase);
    assert_eq!(row.phase, HandoverPhase::Review, "asked before it was sent");
    assert_eq!(live.harness(), source);
    assert_eq!(live.turn_count().await, turns, "a Turn was spent");
    live.host.cancel_handover(&id).await.unwrap();
    let after = word("BACK");
    let answer = live.ask(&only(&after)).await;
    assert!(answer.contains(&after), "the Chat was not given back");
    assert!(live.host.quit().await.is_empty());
}

/// Which installed Harnesses report a sign-in. Costs no model quota.
#[tokio::test]
#[ignore = "contacts the live installed harness; run explicitly with --ignored"]
async fn which_harnesses_are_signed_in() {
    let temp = tempfile::tempdir().unwrap();
    for harness in ["codex", "claude-code", "antigravity"] {
        let signed_in = match login(harness, temp.path()).await {
            Some(LoginState::SignedIn) => "yes",
            Some(LoginState::SignedOut) => "no",
            Some(LoginState::NonSubscription) => "yes, without a subscription",
            Some(LoginState::Unknown) => "unknown",
            None => "not ready or not installed",
        };
        println!("{harness} signed in: {signed_in}");
    }
}

macro_rules! live {
    ($name:ident, $run:ident($($harness:literal),+)) => {
        #[tokio::test]
        #[ignore = "contacts the live installed harness; run explicitly with --ignored"]
        async fn $name() {
            $run($($harness),+).await;
        }
    };
}

live!(command_codex, handoff_while_a_command_runs("codex"));
live!(command_claude, handoff_while_a_command_runs("claude-code"));
live!(
    command_antigravity,
    handoff_while_a_command_runs("antigravity")
);

live!(switch_codex_claude, switch_and_back("codex", "claude-code"));
live!(
    switch_codex_antigravity,
    switch_and_back("codex", "antigravity")
);
live!(
    switch_claude_antigravity,
    switch_and_back("claude-code", "antigravity")
);

live!(
    agent_codex_claude,
    same_agent_other_harness("codex", "claude-code")
);
live!(
    agent_claude_antigravity,
    same_agent_other_harness("claude-code", "antigravity")
);

live!(
    during_codex_claude,
    sent_during_a_turn("codex", "claude-code")
);
live!(
    during_claude_codex,
    sent_during_a_turn("claude-code", "codex")
);
live!(
    signed_out_codex,
    a_signed_out_destination_gives_the_chat_back("claude-code", "codex")
);
live!(
    signed_out_claude,
    a_signed_out_destination_gives_the_chat_back("codex", "claude-code")
);
// Antigravity keeps its sign-in in the keychain, so no empty home signs it out.
