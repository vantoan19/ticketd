use chrono::{Duration, SecondsFormat, Utc};
use ticketd_core::{
    AgentChanges, AgentHarness, BeginHandover, ChatDispatch, ChatSubmissionIntent, Error,
    HandoverPhase, HandoverTiming, HandoverTo, NewChat, RunsWith, Workspace,
};

#[allow(clippy::unwrap_used)]
fn workspace_with_chat(dir: &tempfile::TempDir) -> (Workspace, String) {
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let chat = workspace
        .create_chat(
            None,
            NewChat {
                title: None,
                harness: "claude-code".into(),
                execution_folder: std::env::temp_dir().to_string_lossy().into_owned(),
                folder_managed: false,
                links: Vec::new(),
            },
        )
        .unwrap();
    (workspace, chat.id)
}

fn to_codex(request: &str, chat: &str) -> BeginHandover {
    BeginHandover {
        cancel_restart: None,
        request_id: request.into(),
        chat_id: chat.into(),
        to: HandoverTo {
            harness: Some("codex".into()),
            ..HandoverTo::default()
        },
        timing: HandoverTiming::AfterTurn,
    }
}

/// The same, having agreed that the restart saved for `at` is cancelled.
fn to_codex_cancelling(request: &str, chat: &str, at: &str) -> BeginHandover {
    BeginHandover {
        cancel_restart: Some(at.into()),
        ..to_codex(request, chat)
    }
}

fn at(offset: Duration) -> String {
    (Utc::now() + offset).to_rfc3339_opts(SecondsFormat::Secs, true)
}

#[test]
fn a_pending_handoff_takes_the_queue_and_the_scheduled_restart_and_cancel_gives_them_back()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let (mut workspace, chat) = workspace_with_chat(&dir);
    let restart = at(Duration::hours(2));
    workspace.set_chat_continue_at(&chat, Some(&restart))?;

    let handover = workspace.begin_chat_handover(&to_codex_cancelling("first", &chat, &restart))?;
    assert_eq!(handover.phase, HandoverPhase::Waiting);
    assert_eq!(handover.from.harness, "claude-code");
    assert_eq!(handover.to.harness, "codex");
    assert_eq!(handover.continue_at.as_deref(), Some(restart.as_str()));
    let held = workspace.chat(&chat)?;
    assert!(held.queue_paused);
    assert_eq!(held.continue_at, None);
    assert_eq!(workspace.open_chat_handover(&chat)?, Some(handover.clone()));
    assert_eq!(workspace.open_chat_handovers()?, vec![handover.clone()]);

    let cancelled = workspace.cancel_chat_handover(&handover.id)?;
    assert_eq!(cancelled.phase, HandoverPhase::Cancelled);
    let released = workspace.chat(&chat)?;
    assert!(released.queue_paused, "the Queue waits for the person");
    assert_eq!(released.continue_at.as_deref(), Some(restart.as_str()));
    assert_eq!(workspace.open_chat_handover(&chat)?, None);
    // A second window cancelling the same handoff gets the same answer.
    assert_eq!(workspace.cancel_chat_handover(&handover.id)?, cancelled);
    Ok(())
}

#[test]
fn a_restart_time_that_passed_during_the_hold_is_not_put_back()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let (mut workspace, chat) = workspace_with_chat(&dir);
    let passed = at(Duration::hours(-1));
    workspace.set_chat_continue_at(&chat, Some(&passed))?;
    let handover = workspace.begin_chat_handover(&to_codex_cancelling("first", &chat, &passed))?;

    let cancelled = workspace.cancel_chat_handover(&handover.id)?;

    assert_eq!(cancelled.continue_at.as_deref(), Some(passed.as_str()));
    assert_eq!(workspace.chat(&chat)?.continue_at, None);
    Ok(())
}

#[test]
fn a_stop_or_cancelled_restart_during_the_hold_stays_cancelled()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let (mut workspace, chat) = workspace_with_chat(&dir);
    let restart = at(Duration::hours(2));
    workspace.set_chat_continue_at(&chat, Some(&restart))?;
    let handover = workspace.begin_chat_handover(&to_codex_cancelling("first", &chat, &restart))?;

    assert!(matches!(
        workspace.set_chat_continue_at(&chat, Some(&at(Duration::hours(3)))),
        Err(Error::ChatHandoverPending(open)) if open == handover.id
    ));
    workspace.set_chat_continue_at(&chat, None)?;
    workspace.cancel_chat_handover(&handover.id)?;

    assert_eq!(workspace.chat(&chat)?.continue_at, None);
    Ok(())
}

#[test]
fn one_chat_has_one_pending_handoff_and_a_repeated_request_returns_it()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let (mut workspace, chat) = workspace_with_chat(&dir);
    let mut other_window = Workspace::open(dir.path().join("workspace.sqlite3"))?;
    let handover = workspace.begin_chat_handover(&to_codex("first", &chat))?;

    assert_eq!(
        other_window.begin_chat_handover(&to_codex("first", &chat))?,
        handover
    );
    let mut changed = to_codex("first", &chat);
    changed.timing = HandoverTiming::Stop;
    assert!(matches!(
        workspace.begin_chat_handover(&changed),
        Err(Error::RequestConflict(_))
    ));
    let second = other_window.begin_chat_handover(&to_codex("second", &chat));
    assert!(matches!(
        &second,
        Err(Error::ChatHandoverPending(open)) if *open == handover.id
    ));
    assert_eq!(
        second.map_err(|error| error.to_string()),
        Err("A handoff is waiting in this Chat. Finish or cancel it first.".to_owned())
    );
    Ok(())
}

#[test]
fn a_handoff_needs_a_destination_and_a_chat_that_can_be_handed_over()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let (mut workspace, chat) = workspace_with_chat(&dir);
    let mut same = to_codex("same", &chat);
    same.to.harness = Some("claude-code".into());
    assert!(matches!(
        workspace.begin_chat_handover(&same),
        Err(Error::Chat(_))
    ));
    let mut nobody = to_codex("nobody", &chat);
    nobody.to.agent_id = Some("missing".into());
    assert!(workspace.begin_chat_handover(&nobody).is_err());

    workspace.set_chat_trashed(&chat, true)?;
    assert!(matches!(
        workspace.begin_chat_handover(&to_codex("trashed", &chat)),
        Err(Error::ChatTrashed(_))
    ));
    Ok(())
}

#[test]
fn trashing_the_chat_cancels_its_handoff() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let (mut workspace, chat) = workspace_with_chat(&dir);
    workspace.begin_chat_handover(&to_codex("first", &chat))?;

    workspace.set_chat_trashed(&chat, true)?;
    workspace.set_chat_trashed(&chat, false)?;

    assert_eq!(workspace.open_chat_handover(&chat)?, None);
    Ok(())
}

#[test]
fn nothing_is_recorded_as_sent_while_a_handoff_is_pending() -> Result<(), Box<dyn std::error::Error>>
{
    let dir = tempfile::tempdir()?;
    let (mut workspace, chat) = workspace_with_chat(&dir);
    let input = workspace.save_chat_input(None, &chat, "publish")?;
    let handover = workspace.begin_chat_handover(&to_codex("first", &chat))?;

    for dispatch in [
        ChatDispatch::Direct(ChatSubmissionIntent::NewTurn),
        ChatDispatch::Queued(ChatSubmissionIntent::NewTurn),
        ChatDispatch::Resend,
    ] {
        assert!(matches!(
            workspace.record_chat_dispatch(&chat, &input.id, "attempt", dispatch, None),
            Err(Error::ChatHandoverPending(_))
        ));
    }
    assert!(matches!(
        workspace.begin_chat_sub_agent_input(
            &chat,
            "child",
            "child-attempt",
            "look",
            ChatSubmissionIntent::Steer,
        ),
        Err(Error::ChatHandoverPending(_))
    ));
    assert_eq!(workspace.chat_queue(&chat)?.len(), 1);

    workspace.cancel_chat_handover(&handover.id)?;
    workspace.record_chat_dispatch(
        &chat,
        &input.id,
        "attempt",
        ChatDispatch::Direct(ChatSubmissionIntent::NewTurn),
        None,
    )?;
    Ok(())
}

#[test]
fn a_restored_backup_has_no_pending_handoff() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let (mut workspace, chat) = workspace_with_chat(&dir);
    let restart = at(Duration::hours(2));
    workspace.set_chat_continue_at(&chat, Some(&restart))?;
    workspace.begin_chat_handover(&to_codex_cancelling("zz-request", &chat, &restart))?;
    let backup = dir.path().join("backup.sqlite3");
    workspace.backup(&backup)?;
    assert!(
        !workspace.export()?.to_string().contains("zz-request"),
        "a handoff belongs to this computer and is not exported"
    );
    drop(workspace);

    let target = dir.path().join("restored.sqlite3");
    Workspace::restore(&target, &backup)?;
    let mut restored = Workspace::open(&target)?;

    assert_eq!(restored.open_chat_handover(&chat)?, None);
    assert_eq!(restored.open_chat_handovers()?, Vec::new());
    assert_eq!(restored.chat(&chat)?.continue_at, None);
    restored.begin_chat_handover(&to_codex("after restore", &chat))?;
    Ok(())
}

#[test]
fn a_stop_or_a_newer_message_drops_the_restart_kept_for_cancel()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let (mut workspace, chat) = workspace_with_chat(&dir);
    let restart = at(Duration::hours(2));
    workspace.set_chat_continue_at(&chat, Some(&restart))?;
    let handover = workspace.begin_chat_handover(&to_codex_cancelling("first", &chat, &restart))?;

    workspace.save_chat_input(None, &chat, "don't publish yet")?;
    let cancelled = workspace.cancel_chat_handover(&handover.id)?;

    assert_eq!(cancelled.continue_at, None);
    assert_eq!(workspace.chat(&chat)?.continue_at, None);
    Ok(())
}

#[test]
fn nothing_resumes_the_queue_while_a_handoff_is_pending() -> Result<(), Box<dyn std::error::Error>>
{
    let dir = tempfile::tempdir()?;
    let (mut workspace, chat) = workspace_with_chat(&dir);
    workspace.begin_chat_handover(&to_codex("first", &chat))?;

    assert!(matches!(
        workspace.resume_chat_queue_if(&chat, || true),
        Err(Error::ChatHandoverPending(_))
    ));
    assert!(workspace.chat(&chat)?.queue_paused);
    Ok(())
}

#[test]
fn handing_off_to_an_agent_picks_the_harness_that_agent_runs_on()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let (mut workspace, chat) = workspace_with_chat(&dir);
    let reviewer = workspace
        .create_agent(AgentChanges {
            name: Some("Reviewer".into()),
            runs_with: Some(RunsWith {
                harness: AgentHarness::Codex,
                model: None,
            }),
            ..AgentChanges::default()
        })?
        .agent;
    let mut request = to_codex("first", &chat);
    request.to = HandoverTo {
        agent_id: Some(reviewer.id),
        ..HandoverTo::default()
    };

    let handover = workspace.begin_chat_handover(&request)?;

    assert_eq!(handover.to.harness, "codex");
    assert_eq!(handover.to.agent_name.as_deref(), Some("Reviewer"));
    assert_eq!(workspace.begin_chat_handover(&request)?, handover);
    Ok(())
}

#[test]
fn a_scheduled_restart_is_cancelled_only_with_the_time_the_person_agreed_to()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let (mut workspace, chat) = workspace_with_chat(&dir);
    let reviewer = workspace
        .create_agent(AgentChanges {
            name: Some("Reviewer".into()),
            ..AgentChanges::default()
        })?
        .agent;
    let restart = at(Duration::hours(2));
    workspace.set_chat_continue_at(&chat, Some(&restart))?;

    let switch = to_codex("switch", &chat);
    let mut hand_off = to_codex("hand-off", &chat);
    hand_off.to = HandoverTo {
        agent_id: Some(reviewer.id),
        ..HandoverTo::default()
    };
    for asked in [switch, hand_off] {
        for timing in [
            HandoverTiming::Now,
            HandoverTiming::AfterTurn,
            HandoverTiming::Stop,
        ] {
            for cancel_restart in [None, Some(at(Duration::hours(3)))] {
                let request = BeginHandover {
                    timing,
                    cancel_restart,
                    ..asked.clone()
                };
                assert!(matches!(
                    workspace.begin_chat_handover(&request),
                    Err(Error::RestartScheduled { restart_at }) if restart_at == restart
                ));
            }
        }
    }
    let untouched = workspace.chat(&chat)?;
    assert_eq!(untouched.continue_at.as_deref(), Some(restart.as_str()));
    assert!(!untouched.queue_paused);
    assert_eq!(workspace.open_chat_handover(&chat)?, None);

    let agreed = to_codex_cancelling("agreed", &chat, &restart);
    let handover = workspace.begin_chat_handover(&agreed)?;
    assert_eq!(handover.continue_at.as_deref(), Some(restart.as_str()));
    assert_eq!(workspace.begin_chat_handover(&agreed)?, handover);
    assert!(matches!(
        workspace.begin_chat_handover(&to_codex("agreed", &chat)),
        Err(Error::RequestConflict(_))
    ));
    Ok(())
}

#[test]
fn a_restart_that_another_window_cancelled_or_moved_is_asked_about_as_it_is_now()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let (mut workspace, chat) = workspace_with_chat(&dir);
    let mut other_window = Workspace::open(dir.path().join("workspace.sqlite3"))?;
    let seen = at(Duration::hours(2));
    workspace.set_chat_continue_at(&chat, Some(&seen))?;

    let moved = at(Duration::hours(3));
    other_window.set_chat_continue_at(&chat, Some(&moved))?;
    assert!(matches!(
        workspace.begin_chat_handover(&to_codex_cancelling("first", &chat, &seen)),
        Err(Error::RestartScheduled { restart_at }) if restart_at == moved
    ));

    // It ran or was cancelled meanwhile: nothing is left to agree to.
    other_window.set_chat_continue_at(&chat, None)?;
    let handover = workspace.begin_chat_handover(&to_codex_cancelling("first", &chat, &seen))?;
    assert_eq!(handover.continue_at, None);
    workspace.cancel_chat_handover(&handover.id)?;
    assert_eq!(workspace.chat(&chat)?.continue_at, None);
    Ok(())
}

#[test]
fn a_restart_that_falls_due_during_the_hold_runs_nothing() -> Result<(), Box<dyn std::error::Error>>
{
    let dir = tempfile::tempdir()?;
    let (mut workspace, chat) = workspace_with_chat(&dir);
    let restart = at(Duration::hours(2));
    workspace.set_chat_continue_at(&chat, Some(&restart))?;
    workspace.begin_chat_handover(&to_codex_cancelling("first", &chat, &restart))?;

    let later = Utc::now() + Duration::hours(4);
    assert!(workspace.chat_continues_due_at(later)?.is_empty());
    assert!(!workspace.take_due_chat_continue_at(&chat, later)?);
    Ok(())
}
