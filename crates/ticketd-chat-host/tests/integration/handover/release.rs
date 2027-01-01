//! A held Chat is released only once nothing of its work can still run: what is left is
//! named, and nothing is closed until it has ended.
#![allow(clippy::unwrap_used, clippy::panic)] // test setup and assertions

use ticketd_chat_host::{
    BackgroundTaskEnd, BackgroundTaskKind, BackgroundTaskOutcome, BackgroundTaskStart,
    BranchSessionRequest, CloseOutcome, EventKind, NativeBackgroundTaskId, NativeSessionId,
    NativeSubAgentId, OutstandingKind, OutstandingWork, Release, StartSettings, SubAgentOutcome,
    SubAgentStart, TurnOutcome,
};
use ticketd_core::HandoverPhase;
use ticketd_core::connector_calls::{
    ChangeEnd, ChangeOwner, ConnectorApproval, DEVELOPMENT_CONNECTOR, NewChange,
    ReviewedConnectorTool,
};
use ticketd_test_support::chat::FakeAdapter;

use super::{Fixture, held_error, settle, start_host, turn};

fn kinds(release: &Release) -> Vec<OutstandingKind> {
    kinds_of(&release.outstanding)
}

fn kinds_of(outstanding: &[OutstandingWork]) -> Vec<OutstandingKind> {
    outstanding.iter().map(|work| work.kind).collect()
}

impl Fixture {
    async fn release(&self) -> Release {
        let release = self.host.release(&self.chat).await.unwrap();
        settle(&self.host).await;
        release
    }

    fn released(&self) -> bool {
        self.core()
            .open_chat_handover(&self.chat)
            .unwrap()
            .is_some_and(|handover| {
                handover.released_at.is_some() && handover.phase == HandoverPhase::Review
            })
    }

    fn program_may_be_live(&self) -> bool {
        self.core()
            .chat_program_marks(&self.chat)
            .unwrap()
            .may_be_live()
            .unwrap()
    }

    /// A Chat whose one Turn has ended, its program still running.
    async fn after_a_turn(fake: FakeAdapter) -> Self {
        let f = Self::new(fake);
        f.send("first").await;
        f.end_turn().await;
        f
    }

    /// Opens a change on the running Turn, waiting for approval.
    pub(super) fn open_change(&self) -> NewChange {
        let mut core = self.core();
        let tool = ReviewedConnectorTool::new(
            DEVELOPMENT_CONNECTOR,
            "update_note",
            "Update note",
            ticketd_core::connector_setup::ToolKind::Change,
            &serde_json::json!({}),
        );
        let review = core
            .review_connector_tools(DEVELOPMENT_CONNECTOR, &[tool])
            .unwrap()
            .remove(0)
            .key;
        let change = NewChange {
            id: uuid::Uuid::new_v4(),
            owner: ChangeOwner {
                chat_id: self.chat.clone(),
                run_id: None,
                generation: core.chat_change_cursor().unwrap().0,
            },
            turn_id: core.chat(&self.chat).unwrap().active_turn.unwrap().id,
            participant_id: None,
            agent_id: None,
            advice_lead_chat_id: None,
            connector: DEVELOPMENT_CONNECTOR.into(),
            tool: "update_note".into(),
            review,
            fingerprint: [1; 32],
            place: "note-1".into(),
            target: "The example note".into(),
            again: false,
        };
        core.open_connector_change(&change, false, || true).unwrap();
        change
    }

    /// As if the approved change had left for the service.
    pub(super) fn mark_sending(&self, change: &NewChange) {
        rusqlite::Connection::open(&self.path)
            .unwrap()
            .execute(
                "UPDATE connector_calls SET state = 'sending', sent_at = '2027-01-01T00:00:00Z'
                 WHERE id = ?1",
                [change.id.to_string()],
            )
            .unwrap();
    }

    fn change_state(&self, change: &NewChange) -> String {
        rusqlite::Connection::open(&self.path)
            .unwrap()
            .query_row(
                "SELECT state FROM connector_calls WHERE id = ?1",
                [change.id.to_string()],
                |row| row.get(0),
            )
            .unwrap()
    }
}

#[tokio::test(start_paused = true)]
async fn a_chat_with_nothing_running_is_released_and_its_program_closed() {
    let f = Fixture::after_a_turn(FakeAdapter::codex()).await;
    assert!(f.program_may_be_live());
    f.begin().await;
    assert!(f.live().await.held_idle);

    assert_eq!(f.release().await, Release::default());

    assert_eq!(f.closes(), 1);
    assert!(!f.program_may_be_live());
    assert!(f.released());
}

#[tokio::test(start_paused = true)]
async fn a_running_turn_stays_outstanding_after_stop_is_accepted() {
    let f = Fixture::new(FakeAdapter::codex());
    f.send("first").await;
    f.begin().await;
    assert!(!f.live().await.held_idle);

    let running = f.release().await;
    assert_eq!(kinds(&running), [OutstandingKind::Turn]);
    assert!(running.outstanding[0].stoppable);
    assert!(!running.outstanding[0].stopping);

    let turn_id = running.outstanding[0].id.clone();
    f.host.stop_handover_work(&f.chat, &turn_id).await.unwrap();
    settle(&f.host).await;
    let stopping = f.release().await;
    assert_eq!(kinds(&stopping), [OutstandingKind::Turn]);
    assert!(stopping.outstanding[0].stopping);
    assert_eq!(f.closes(), 0);
    assert!(!f.released());

    f.emit(EventKind::TurnEnded {
        turn: turn("turn-1"),
        outcome: TurnOutcome::Interrupted,
        submissions: Vec::new(),
    })
    .await;

    assert_eq!(f.release().await, Release::default());
    assert!(f.released());
}

#[tokio::test(start_paused = true)]
async fn sub_agents_and_background_tasks_are_named_until_they_end() {
    let f = Fixture::new(FakeAdapter::codex());
    f.send("first").await;
    f.emit(EventKind::SubAgentStarted(SubAgentStart {
        sub_agent: NativeSubAgentId::new("child"),
        run: Some("run".into()),
        parent: None,
        tool: None,
        started_by_person: false,
        background: true,
        native: serde_json::json!({"description": "Worker"}),
    }))
    .await;
    f.emit(EventKind::BackgroundTaskStarted(BackgroundTaskStart {
        task: NativeBackgroundTaskId::new("sh"),
        run: None,
        kind: BackgroundTaskKind::Command,
        owner: None,
        tool: None,
        title: Some("Watch the log".into()),
        command: None,
        output_file: None,
    }))
    .await;
    f.end_turn().await;
    f.begin().await;

    let running = f.release().await;

    let named = |kind, id: &str, title: &str| OutstandingWork {
        id: id.into(),
        kind,
        title: title.into(),
        stoppable: true,
        stopping: false,
    };
    assert_eq!(
        running.outstanding,
        [
            named(OutstandingKind::SubAgent, "child", "Worker"),
            named(OutstandingKind::BackgroundTask, "sh", "Watch the log"),
        ]
    );
    assert_eq!(f.closes(), 0);

    f.emit(EventKind::SubAgentEnded {
        sub_agent: NativeSubAgentId::new("child"),
        run: Some("run".into()),
        outcome: SubAgentOutcome::Completed,
        detail: None,
    })
    .await;
    f.emit(EventKind::BackgroundTaskEnded(BackgroundTaskEnd {
        task: NativeBackgroundTaskId::new("sh"),
        run: None,
        outcome: BackgroundTaskOutcome::Completed,
        summary: None,
        output_file: None,
        exit_code: Some(0),
        detail: None,
    }))
    .await;

    assert_eq!(f.release().await, Release::default());
}

#[tokio::test(start_paused = true)]
async fn a_message_lost_with_the_program_blocks_until_it_is_set_aside() {
    let f = Fixture::new(FakeAdapter::claude());
    let message = f.send("first").await;
    f.begin().await;
    f.fake.lose_process().await;
    settle(&f.host).await;

    let unknown = f.release().await;

    assert_eq!(kinds(&unknown), [OutstandingKind::Message]);
    assert_eq!(unknown.outstanding[0].id, message.id);
    assert_eq!(unknown.outstanding[0].title, "first");

    f.core()
        .discard_uncertain_chat_submission(&f.chat, &message.id)
        .unwrap();
    assert_eq!(f.release().await, Release::default());
}

#[tokio::test(start_paused = true)]
async fn setting_the_last_message_aside_opens_the_review_by_itself() {
    let f = Fixture::new(FakeAdapter::claude());
    let message = f.send("first").await;
    let handover = f.begin().await;
    f.fake.lose_process().await;
    settle(&f.host).await;

    // As the desktop does.
    f.core()
        .discard_uncertain_chat_submission(&f.chat, &message.id)
        .unwrap();
    f.host.notify_changed(&f.chat).await.unwrap();
    settle(&f.host).await;

    let row = f.core().chat_handover(&handover.id).unwrap();
    assert_eq!(row.phase, HandoverPhase::Review);
}

#[tokio::test(start_paused = true)]
async fn a_turn_lost_with_its_program_does_not_block_and_is_reported() {
    let f = Fixture::new(FakeAdapter::codex());
    f.send("first").await;
    f.begin().await;
    f.fake.lose_process().await;
    settle(&f.host).await;

    let release = f.release().await;

    assert_eq!(release.outstanding, []);
    assert!(release.lost_turn.is_some());
    assert!(f.released());
}

#[tokio::test(start_paused = true)]
async fn an_unconfirmed_close_releases_only_once_a_later_one_is_confirmed() {
    let f = Fixture::after_a_turn(FakeAdapter::codex()).await;
    f.fake.set_close_outcome(CloseOutcome::Unconfirmed {
        reason: "child processes may remain".to_owned(),
    });
    f.begin().await;

    assert_eq!(kinds(&f.release().await), [OutstandingKind::Program]);
    assert!(!f.released());

    f.fake
        .set_close_outcome(CloseOutcome::Confirmed { exit_code: Some(0) });
    assert_eq!(f.release().await, Release::default());
    assert!(f.released());
}

#[tokio::test(start_paused = true)]
async fn a_close_that_times_out_is_not_a_proof() {
    let f = Fixture::after_a_turn(FakeAdapter::codex()).await;
    let _never = f.fake.hold_next_close();
    // Whatever tries again by itself gets no proof either.
    f.fake.set_close_outcome(CloseOutcome::Unconfirmed {
        reason: "child processes may remain".to_owned(),
    });
    f.begin().await;
    tokio::time::sleep(std::time::Duration::from_secs(30)).await;
    settle(&f.host).await;

    assert!(!f.released());
    assert_eq!(
        kinds_of(&f.live().await.outstanding),
        [OutstandingKind::Program]
    );

    f.fake
        .set_close_outcome(CloseOutcome::Confirmed { exit_code: Some(0) });
    assert_eq!(f.release().await, Release::default());
}

#[tokio::test(start_paused = true)]
async fn after_a_restart_an_unconfirmed_program_still_blocks() {
    let mut f = Fixture::after_a_turn(FakeAdapter::codex()).await;
    f.fake.set_close_outcome(CloseOutcome::Unconfirmed {
        reason: "child processes may remain".to_owned(),
    });
    f.begin().await;

    f.host = start_host(&f.path, &FakeAdapter::codex());

    assert_eq!(kinds(&f.release().await), [OutstandingKind::Program]);
    assert!(!f.released());
}

#[tokio::test(start_paused = true)]
async fn what_is_still_being_saved_is_outstanding() {
    let f = Fixture::new(FakeAdapter::codex());
    f.send("first").await;
    f.begin().await;
    let writer = rusqlite::Connection::open(&f.path).unwrap();
    writer.execute_batch("BEGIN IMMEDIATE").unwrap();
    assert!(
        f.fake
            .emit(EventKind::TurnEnded {
                turn: turn("turn-1"),
                outcome: TurnOutcome::Completed,
                submissions: Vec::new(),
            })
            .await
    );
    // Let the host read the ending; it can't be settled while the writer holds on.
    tokio::time::sleep(std::time::Duration::from_millis(1)).await;

    let release = f.host.release(&f.chat).await.unwrap();
    assert_eq!(kinds(&release), [OutstandingKind::Saving]);
    assert_eq!(f.closes(), 0);

    writer.execute_batch("ROLLBACK").unwrap();
    settle(&f.host).await;
    assert_eq!(f.release().await, Release::default());
}

#[tokio::test(start_paused = true)]
async fn a_change_waiting_for_approval_is_closed_as_not_sent() {
    let f = Fixture::new(FakeAdapter::codex());
    f.send("first").await;
    let change = f.open_change();
    let proof = f.fake.opens()[0].secret.unwrap();
    let admission = f
        .host
        .admit_caller(
            Some(proof),
            &ticketd_core::app_channel::CallerClaims::default(),
        )
        .unwrap();
    let approval = ConnectorApproval {
        call_id: change.id,
        asker: "An agent in this Chat".into(),
        service: "Development Connector".into(),
        action: "update a note".into(),
        tool_label: None,
        account: None,
        place_title: None,
        place: "note-1".into(),
        before: None,
        preview: None,
        exact: "{}".into(),
        prior_uncertain: false,
        prior_uncertain_call: None,
        tool_review: None,
        always_allow: false,
    };
    let host = f.host.clone();
    let asked = tokio::spawn(async move { host.ask_connector_approval(admission, approval).await });
    settle(&f.host).await;
    f.end_turn().await;
    f.begin().await;

    assert_eq!(f.release().await, Release::default());

    assert!(asked.await.unwrap().is_err());
    assert_eq!(f.change_state(&change), "not_made");
    // The review says so, for the next Agent to ask again.
    let id = f.core().open_chat_handover(&f.chat).unwrap().unwrap().id;
    let brief = f.core().chat_handover_brief(&id).unwrap();
    assert!(
        brief
            .sections
            .iter()
            .any(|section| section.body.contains("never approved")),
        "{:?}",
        brief.sections
    );
}

#[tokio::test(start_paused = true)]
async fn a_change_being_sent_is_outstanding_until_it_settles() {
    let f = Fixture::new(FakeAdapter::codex());
    f.send("first").await;
    let change = f.open_change();
    f.mark_sending(&change);
    f.end_turn().await;
    f.begin().await;

    let sending = f.release().await;
    assert_eq!(kinds(&sending), [OutstandingKind::ServiceChange]);
    assert_eq!(sending.outstanding[0].title, "The example note");

    f.core()
        .finish_connector_change(
            change.id,
            &change.owner,
            ChangeEnd::NotConfirmed {
                why: "The service did not answer.".into(),
            },
        )
        .unwrap();
    assert_eq!(f.release().await, Release::default());
}

fn branch(f: &Fixture) -> BranchSessionRequest {
    BranchSessionRequest {
        source_chat_id: f.chat.clone(),
        harness: "codex".to_owned(),
        codex_account: None,
        working_directory: f._dir.path().to_path_buf(),
        source_session: NativeSessionId::new("native-1"),
        up_to: "message-1".to_owned(),
        settings: StartSettings::default(),
        recorded_settings: None,
    }
}

#[tokio::test(start_paused = true)]
async fn a_held_chat_is_not_branched() {
    let f = Fixture::after_a_turn(FakeAdapter::codex()).await;
    f.begin().await;

    assert!(held_error(f.host.branch_session(branch(&f)).await));
    assert_eq!(f.fake.opens().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_branch_already_running_keeps_the_chat_from_being_released() {
    let f = Fixture::new(FakeAdapter::codex());
    f.send("first").await;
    f.end_turn().await;
    let opened = f.fake.hold_next_open();
    let (host, request) = (f.host.clone(), branch(&f));
    let branching = tokio::spawn(async move { host.branch_session(request).await });
    settle(&f.host).await;
    f.begin().await;

    assert_eq!(kinds(&f.release().await), [OutstandingKind::Program]);

    opened.send(()).unwrap();
    branching.await.unwrap().unwrap();
    assert_eq!(f.release().await, Release::default());
}

#[tokio::test(start_paused = true)]
async fn a_chat_that_never_ran_is_released_at_once() {
    let f = Fixture::new(FakeAdapter::codex());
    f.begin().await;

    assert_eq!(f.release().await, Release::default());
    assert_eq!(f.fake.opens().len(), 0);
}
