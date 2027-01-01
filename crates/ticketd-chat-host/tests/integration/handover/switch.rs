//! A Chat nobody is responsible for switches its Harness: a new session on each side,
//! only the reviewed words, and each Turn keeps what it did under IDs both sides use.
#![allow(clippy::unwrap_used, clippy::panic)] // test setup and assertions

use serde_json::json;
use ticketd_chat_host::{
    AppliesFrom, BackgroundTaskEnd, BackgroundTaskKind, BackgroundTaskOutcome,
    BackgroundTaskOutputDelta, BackgroundTaskStart, ChatHost, DeliveryEvidence, EventKind,
    HarnessSettings, NativeBackgroundTaskId, NativeItemId, NativeSessionId, NativeSubAgentId,
    NoticeKind, OpenRequest, ProviderDetail, SessionStart, Setting, SettingOption, SubAgentOutcome,
    SubAgentStart, Submission, ToolStatus, TurnOutcome,
};
use ticketd_core::{
    BeginHandover, BriefEdit, ChatAttachmentContent, ChatItem, ContinueHandover, HandoverPhase,
    HandoverTiming, HandoverTo, NewChat,
};
use ticketd_test_support::chat::{FakeAdapter, SubmitReply, Written};

use super::r#continue::{antigravity, problem};
use super::{Fixture, host_with, recorded, settings, settle, turn};

mod agents;
mod journey;
mod kinds;
mod limit;

/// What a program reports about its model: the chosen one, which one replied when that
/// was another, and the ones it offers, each with its name and the model it runs.
fn reports_model(
    chosen: &str,
    answered_by: Option<&str>,
    offers: &[(&str, &str, Option<&str>)],
) -> EventKind {
    let options = offers
        .iter()
        .map(|(id, name, runs)| SettingOption {
            id: (*id).to_owned(),
            label: (*name).to_owned(),
            description: None,
            is_default: *id == "default",
            resolved: runs.map(str::to_owned),
            permission: None,
            allowed: true,
        })
        .collect();
    EventKind::SettingsState(HarnessSettings {
        model: Some(Setting {
            current: Some(chosen.to_owned()),
            options,
            unchangeable: None,
            applies_from: AppliesFrom::NextTurn,
            answered_by: answered_by.map(str::to_owned),
        }),
        effort: None,
        permission: None,
    })
}

#[tokio::test(start_paused = true)]
async fn each_turn_keeps_the_name_of_the_model_its_own_harness_reported() {
    let three = Three::new("codex");
    three.f.send("First.").await;
    let number = three.takes("codex").await;
    three
        .emit(
            "codex",
            reports_model("model-a", None, &[("model-a", "Model A", None)]),
        )
        .await;
    three.ends("codex", number).await;

    let id = three.begin("switch", "claude-code").await;
    three.go_on(&id, "go").await;
    let number = three.takes("claude-code").await;
    // The program answered with another model than the one chosen.
    three
        .emit(
            "claude-code",
            reports_model("model-b", Some("model-c"), &[("model-c", "Model C", None)]),
        )
        .await;
    three.ends("claude-code", number).await;

    three.f.send("Third.").await;
    let number = three.takes("claude-code").await;
    // What the default choice runs is another model later, so its own name says nothing.
    three
        .emit(
            "claude-code",
            reports_model(
                "default",
                None,
                &[
                    ("default", "Default (recommended)", Some("model-d")),
                    ("d", "Model D", Some("model-d")),
                ],
            ),
        )
        .await;
    three.ends("claude-code", number).await;

    let snapshot = three.f.core().chat_snapshot(&three.f.chat, 500).unwrap();
    let models: Vec<(String, Option<String>)> = snapshot
        .items
        .into_iter()
        .filter_map(|item| match item {
            ChatItem::Turn(turn) => Some((turn.harness, turn.model)),
            _ => None,
        })
        .collect();
    assert_eq!(
        models,
        [
            ("codex".to_owned(), Some("Model A".to_owned())),
            ("claude-code".to_owned(), Some("Model C".to_owned())),
            ("claude-code".to_owned(), Some("Model D".to_owned())),
        ]
    );
}

/// A Chat on the first Harness, with the two others installed beside it.
struct Three {
    f: Fixture,
    codex: FakeAdapter,
    claude: FakeAdapter,
    antigravity: FakeAdapter,
}

fn submissions(fake: &FakeAdapter) -> Vec<Submission> {
    fake.written()
        .into_iter()
        .filter_map(|written| match written {
            Written::Submit(submission) => Some(submission),
            _ => None,
        })
        .collect()
}

/// Everything a submission hands the program.
fn words(submission: &Submission) -> String {
    format!("{}\n{}", submission.context.concat(), submission.text)
}

impl Three {
    fn new(from: &str) -> Self {
        let (codex, claude, antigravity) =
            (FakeAdapter::codex(), FakeAdapter::claude(), antigravity());
        let source = match from {
            "codex" => &codex,
            "claude-code" => &claude,
            _ => &antigravity,
        };
        let mut f = Fixture::new(source.clone());
        f.host = Self::host(&f, [&codex, &claude, &antigravity]);
        Self {
            f,
            codex,
            claude,
            antigravity,
        }
    }

    fn host(f: &Fixture, fakes: [&FakeAdapter; 3]) -> ChatHost {
        host_with(&f.path, &fakes)
    }

    fn restart(&mut self) {
        self.f.host = Self::host(&self.f, [&self.codex, &self.claude, &self.antigravity]);
    }

    fn fake(&self, harness: &str) -> &FakeAdapter {
        match harness {
            "codex" => &self.codex,
            "claude-code" => &self.claude,
            _ => &self.antigravity,
        }
    }

    fn harness(&self) -> String {
        self.f.core().chat(&self.f.chat).unwrap().harness
    }

    async fn emit(&self, harness: &str, kind: EventKind) {
        assert!(self.fake(harness).emit(kind).await);
        settle(&self.f.host).await;
    }

    /// The program takes the last message it was given and names its session and Turn.
    /// Returns how many messages it has had, which numbers the Turn.
    async fn takes(&self, harness: &str) -> usize {
        let sent = submissions(self.fake(harness));
        let number = sent.len();
        let native = turn(&format!("turn-{number}"));
        self.emit(
            harness,
            EventKind::SessionIdentified {
                native_session: NativeSessionId::new("shared"),
            },
        )
        .await;
        // Claude Code never acknowledges a new Turn by itself.
        if harness == "claude-code" {
            let submission = sent[number - 1].submission.clone();
            self.emit(
                harness,
                EventKind::TurnStarted {
                    turn: native.clone(),
                    origin: None,
                },
            )
            .await;
            self.emit(
                harness,
                EventKind::SubmissionEvidence {
                    submission,
                    evidence: DeliveryEvidence::Processing { turn: native },
                },
            )
            .await;
        }
        number
    }

    async fn ends(&self, harness: &str, number: usize) {
        self.emit(
            harness,
            EventKind::TurnEnded {
                turn: turn(&format!("turn-{number}")),
                outcome: TurnOutcome::Completed,
                submissions: Vec::new(),
            },
        )
        .await;
    }

    /// A whole Turn. Every Harness here names its session, Turns, Steps, answers,
    /// Sub-agent, runs and Background task as the others do.
    async fn works(&self, harness: &str, answer: &str) {
        let number = self.takes(harness).await;
        let native = turn(&format!("turn-{number}"));
        let said = format!("{harness}-{number}");
        let sub_agent = NativeSubAgentId::new("helper");
        let task = NativeBackgroundTaskId::new("task");
        let run = Some(format!("run-{number}"));
        for kind in [
            EventKind::ToolUpdated {
                turn: native.clone(),
                item: NativeItemId::new(format!("step-{number}")),
                title: "Run".to_owned(),
                status: ToolStatus::Succeeded,
                output: Some(said.clone()),
                detail: None,
            },
            EventKind::SubAgentStarted(SubAgentStart {
                sub_agent: sub_agent.clone(),
                run: run.clone(),
                parent: None,
                tool: None,
                background: false,
                started_by_person: false,
                native: json!({ "description": "Helper" }),
            }),
            EventKind::SubAgentEnded {
                sub_agent,
                run: run.clone(),
                outcome: SubAgentOutcome::Completed,
                detail: None,
            },
            EventKind::BackgroundTaskStarted(BackgroundTaskStart {
                task: task.clone(),
                run: run.clone(),
                kind: BackgroundTaskKind::Command,
                owner: None,
                tool: None,
                title: Some(said.clone()),
                command: None,
                output_file: None,
            }),
            EventKind::BackgroundTaskOutputDelta(BackgroundTaskOutputDelta {
                task: task.clone(),
                run: run.clone(),
                text: said.clone(),
            }),
            EventKind::BackgroundTaskEnded(BackgroundTaskEnd {
                task,
                run,
                outcome: BackgroundTaskOutcome::Completed,
                summary: None,
                exit_code: None,
                detail: None,
                output_file: None,
            }),
            EventKind::MessageCompleted {
                turn: native,
                item: NativeItemId::new(format!("answer-{number}")),
                text: answer.to_owned(),
            },
        ] {
            self.emit(harness, kind).await;
        }
        self.ends(harness, number).await;
    }

    async fn begin(&self, request: &str, to: &str) -> String {
        let to = HandoverTo {
            harness: Some(to.to_owned()),
            ..HandoverTo::default()
        };
        self.begin_to(request, to).await
    }

    async fn begin_to(&self, request: &str, to: HandoverTo) -> String {
        let handover = self
            .f
            .host
            .begin_handover(BeginHandover {
                cancel_restart: None,
                request_id: request.to_owned(),
                chat_id: self.f.chat.clone(),
                to,
                timing: HandoverTiming::Now,
            })
            .await
            .unwrap();
        settle(&self.f.host).await;
        handover.id
    }

    async fn go_on(&self, id: &str, request: &str) {
        let mut core = self.f.core();
        let saved = core.save_chat_handover_draft(id, "Carry on.").unwrap();
        let request = ContinueHandover {
            draft_revision: saved.draft_revision,
            handover_id: id.to_owned(),
            request_id: request.to_owned(),
            text: "Carry on.".to_owned(),
            seen: core.chat_handover_review(id).unwrap().parts,
            ..ContinueHandover::default()
        };
        self.f.host.continue_handover(request).await.unwrap();
        settle(&self.f.host).await;
    }

    fn phase(&self, id: &str) -> HandoverPhase {
        self.f.core().chat_handover(id).unwrap().phase
    }

    /// Takes out of the brief every excerpt that has `marker`.
    fn leaves_out(&self, id: &str, marker: &str) {
        let mut core = self.f.core();
        let removals: Vec<BriefEdit> = core
            .chat_handover_brief(id)
            .unwrap()
            .sections
            .into_iter()
            .filter(|section| section.body.contains(marker))
            .map(|section| BriefEdit::Remove { id: section.id })
            .collect();
        assert!(!removals.is_empty());
        core.edit_chat_handover_brief(id, &removals).unwrap();
    }

    /// Each Step's and each Background task's Harness, next to what that Turn said.
    fn assert_each_turn_kept_its_own(&self) {
        let core = self.f.core();
        let snapshot = core.chat_snapshot(&self.f.chat, 500).unwrap();
        let by = |turn: Option<&str>, position| {
            snapshot
                .turn_harnesses
                .of(turn, position, "unrecorded")
                .to_owned()
        };
        let steps: Vec<(String, String)> = snapshot
            .items
            .iter()
            .filter_map(|item| match item {
                ChatItem::Tool(tool) => Some((
                    by(tool.turn_id.as_deref(), tool.position),
                    tool.output.clone().unwrap_or_default(),
                )),
                _ => None,
            })
            .collect();
        let pair = |harness: &str, number| (harness.to_owned(), format!("{harness}-{number}"));
        assert_eq!(
            steps,
            [
                pair("codex", 1),
                pair("claude-code", 1),
                pair("claude-code", 2),
                pair("codex", 2),
            ]
        );
        let runs: Vec<String> = snapshot.sub_agents[0]
            .runs
            .iter()
            .map(|run| by(run.turn_id.as_deref(), run.position))
            .collect();
        assert_eq!(runs, ["codex", "claude-code", "claude-code", "codex"]);
        let tasks: Vec<(String, String, String)> = core
            .chat_background_tasks(&self.f.chat)
            .unwrap()
            .into_iter()
            .map(|task| {
                (
                    by(task.turn_id.as_deref(), task.position),
                    task.title.unwrap_or_default(),
                    task.output_preview,
                )
            })
            .collect();
        let task = |harness: &str, number| {
            let said = format!("{harness}-{number}");
            (harness.to_owned(), said.clone(), said)
        };
        // Claude Code named its second run of the task in the same session: it replaced
        // the first.
        assert_eq!(
            tasks,
            [task("codex", 1), task("claude-code", 2), task("codex", 2)]
        );
        let dividers: Vec<(String, String)> = snapshot
            .items
            .iter()
            .filter_map(|item| match item {
                ChatItem::Message(message) => message.handover.as_ref(),
                _ => None,
            })
            .map(|divider| (divider.from.harness.clone(), divider.to.harness.clone()))
            .collect();
        assert_eq!(
            dividers,
            [
                ("codex".to_owned(), "claude-code".to_owned()),
                ("claude-code".to_owned(), "codex".to_owned()),
            ]
        );
    }
}

fn permission(open: &OpenRequest) -> Option<&str> {
    open.settings.permission.as_deref()
}

#[tokio::test(start_paused = true)]
async fn codex_to_claude_code_and_back_starts_fresh_with_only_the_reviewed_words() {
    let mut h = Three::new("codex");
    h.f.send("Build the MARKER page.").await;
    h.emit("codex", recorded("full-access")).await;
    h.emit("codex", EventKind::SettingsState(settings("full-access")))
        .await;
    h.works("codex", "Built the MARKER page.").await;

    let away = h.begin("away", "claude-code").await;
    h.leaves_out(&away, "MARKER");
    h.go_on(&away, "first").await;
    h.works("claude-code", "Checked it.").await;
    assert_eq!(h.phase(&away), HandoverPhase::Accepted);
    h.f.send("And refunds?").await;
    h.works("claude-code", "Refunds too.").await;

    let back = h.begin("back", "codex").await;
    assert!(h.f.core().chat_handover_review(&back).unwrap().returning);
    h.go_on(&back, "second").await;
    h.works("codex", "Done.").await;
    assert_eq!(h.phase(&back), HandoverPhase::Accepted);

    let (codex, claude) = (h.codex.opens(), h.claude.opens());
    assert_eq!((codex.len(), claude.len()), (2, 1), "three sessions");
    assert!(
        codex
            .iter()
            .chain(&claude)
            .all(|open| open.session == SessionStart::New)
    );
    // Never with what the other side was allowed.
    assert_eq!(permission(&claude[0]), Some("default"));
    assert_eq!(permission(&codex[1]), Some("own"));

    let to_claude = submissions(&h.claude);
    let to_codex = submissions(&h.codex);
    assert_eq!(to_claude.len(), 2);
    assert_eq!(to_codex.len(), 2);
    assert_eq!(to_claude[0].text, "Carry on.");
    assert_eq!(to_codex[1].text, "Carry on.");
    assert_eq!(to_claude[1].text, "And refunds?");
    assert!(words(&to_codex[1]).contains("Refunds too."));

    h.assert_each_turn_kept_its_own();
    h.restart();
    h.assert_each_turn_kept_its_own();
    h.f.send("Once more.").await;
    let next = submissions(&h.codex);
    assert_eq!(next[2].text, "Once more.");
    for sent in to_claude.iter().chain(&next[1..]) {
        assert!(!words(sent).contains("MARKER"), "{}", words(sent));
    }
}

/// The program switched to gets what a new Chat of its Harness gets, and nothing the
/// source's session ran with. Only the permission differs: a handoff asks.
#[tokio::test(start_paused = true)]
async fn the_program_switched_to_is_opened_as_a_new_chat_of_its_harness_is() {
    const HARNESSES: [&str; 3] = ["codex", "claude-code", "antigravity"];
    let ran_with = EventKind::Notice {
        turn: None,
        kind: NoticeKind::EffectiveSettings,
        message: String::new(),
        detail: Some(ProviderDetail::new(
            "settings",
            r#"{"model":"source-model","effort":"high","permission":"full-access"}"#,
        )),
    };
    for from in HARNESSES {
        for to in HARNESSES.into_iter().filter(|to| *to != from) {
            let h = Three::new(from);
            h.f.send("Build the refund page.").await;
            h.emit(from, ran_with.clone()).await;
            h.works(from, "Built it.").await;
            let id = h.begin("switch", to).await;
            h.go_on(&id, "taken").await;
            let new = Three::new(to);
            new.f.send("Build the refund page.").await;

            let switched = h.fake(to).opens().pop().unwrap();
            let fresh = new.fake(to).opens().pop().unwrap();
            let runs_with = |open: &OpenRequest| {
                (
                    open.session.clone(),
                    open.settings.model.clone(),
                    open.settings.effort.clone(),
                    open.recorded_settings.clone(),
                    open.codex_account.clone(),
                    open.unattended.clone(),
                    open.ticketd_cli.clone(),
                    open.taken_over,
                    open.isolate_memory,
                )
            };
            assert_eq!(runs_with(&switched), runs_with(&fresh), "{from} to {to}");
        }
    }
}

#[tokio::test(start_paused = true)]
async fn every_direction_can_be_refused_and_then_accepted() {
    const HARNESSES: [(&str, &str, &str); 3] = [
        ("codex", "Codex", "own"),
        ("claude-code", "Claude Code", "default"),
        ("antigravity", "Antigravity", "default"),
    ];
    for (from, _, _) in HARNESSES {
        for (to, name, asks) in HARNESSES {
            if from == to {
                continue;
            }
            let h = Three::new(from);
            h.f.send("Build the refund page.").await;
            h.works(from, "Built it.").await;
            let before = h.f.core().chat(&h.f.chat).unwrap().effective_settings;
            let id = h.begin("switch", to).await;

            h.fake(to).fail_next_open(problem("No seat left."));
            h.go_on(&id, "no-program").await;
            assert_given_back(
                &h,
                &id,
                from,
                &format!("{name} couldn't start: No seat left."),
            );
            assert!(submissions(h.fake(to)).is_empty(), "{from} to {to}");

            h.fake(to)
                .script_submit(SubmitReply::Reject("Too long".into()));
            h.go_on(&id, "refused").await;
            settle(&h.f.host).await;
            assert_given_back(&h, &id, from, "Too long");
            assert_eq!(
                h.f.core().chat(&h.f.chat).unwrap().effective_settings,
                before
            );

            h.go_on(&id, "taken").await;
            // An accepting fake numbers the Turns it starts, and it refused one input.
            let number = h.takes(to).await - usize::from(to != "claude-code");
            h.ends(to, number).await;

            assert_eq!(h.phase(&id), HandoverPhase::Accepted, "{from} to {to}");
            assert_eq!(h.harness(), to);
            let sent = submissions(h.fake(to));
            let last = sent.last().unwrap();
            assert_eq!(last.text, "Carry on.");
            assert!(words(last).contains("Build the refund page."));
            let opens = h.fake(to).opens();
            let open = opens.last().unwrap();
            assert_eq!(open.session, SessionStart::New);
            assert_eq!(permission(open), Some(asks));
            assert_eq!(submissions(h.fake(from)).len(), 1);
        }
    }
}

fn assert_given_back(h: &Three, id: &str, from: &str, reason: &str) {
    let row = h.f.core().chat_handover(id).unwrap();
    assert_eq!(row.phase, HandoverPhase::Review, "{row:?}");
    let kept = row.refusal.unwrap_or_default();
    assert!(kept.contains(reason), "{from}: {kept}");
    assert_eq!(h.harness(), from);
}

#[tokio::test(start_paused = true)]
async fn nothing_of_the_old_program_stays_in_an_open_window() {
    let h = Three::new("codex");
    h.f.send("Build the refund page.").await;
    h.emit("codex", EventKind::SettingsState(settings("full-access")))
        .await;
    h.emit(
        "codex",
        EventKind::CommandsListed(vec![ticketd_chat_host::HarnessCommand {
            name: "old-command".to_owned(),
            description: None,
        }]),
    )
    .await;
    h.works("codex", "Built it.").await;
    let before = h.f.live().await;
    assert!(!before.commands.is_empty() && before.settings.is_some());

    let id = h.begin("switch", "claude-code").await;
    h.go_on(&id, "go").await;
    h.takes("claude-code").await;

    let live = h.f.live().await;
    assert!(!live.held);
    assert_eq!(live.commands, []);
    assert_eq!(live.settings, None);
    assert_eq!(live.context, None);
    assert_eq!(live.steering, None, "Claude Code cannot steer");
    assert_eq!((live.sub_agents, live.background_tasks), (0, 0));
    assert!(live.sub_agent_direct_input.is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_new_chat_starts_as_it_did_before_the_switch() {
    let h = Three::new("codex");
    h.f.send("Build the refund page.").await;
    h.works("codex", "Built it.").await;
    let id = h.begin("switch", "claude-code").await;
    h.go_on(&id, "go").await;
    h.works("claude-code", "Checked it.").await;

    let next =
        h.f.core()
            .create_chat(
                None,
                NewChat {
                    title: None,
                    harness: "codex".into(),
                    execution_folder: h.f.core().chat(&h.f.chat).unwrap().execution_folder,
                    folder_managed: false,
                    links: Vec::new(),
                },
            )
            .unwrap()
            .id;
    h.f.host
        .send(&next, None, "Hello.", ticketd_chat_host::SendMode::Auto)
        .await
        .unwrap();
    settle(&h.f.host).await;

    let opens = h.codex.opens();
    assert_eq!(opens.len(), 2);
    assert_eq!(opens[1].settings, opens[0].settings);
    assert_eq!(opens[1].codex_account, opens[0].codex_account);
}

/// A switch asked for while the Turn runs, with its own draft beside a queued message:
/// neither the end of the Turn nor a restart sends or loses either, and Continue sends
/// the draft once.
#[tokio::test(start_paused = true)]
async fn a_switchs_draft_waits_through_the_turn_and_a_restart_and_is_sent_once() {
    let file = ChatAttachmentContent::from_data_url(
        "notes.txt",
        "data:text/plain;base64,c25hcHNob3Q=",
        100,
    )
    .unwrap();
    let mut h = Three::new("codex");
    h.f.send("Build the refund page.").await;
    h.takes("codex").await;
    let id =
        h.f.host
            .begin_handover(BeginHandover {
                cancel_restart: None,
                request_id: "switch".into(),
                chat_id: h.f.chat.clone(),
                to: HandoverTo {
                    harness: Some("claude-code".into()),
                    ..HandoverTo::default()
                },
                timing: HandoverTiming::AfterTurn,
            })
            .await
            .unwrap()
            .id;
    let mut core = h.f.core();
    core.save_chat_handover_draft(&id, "Check duplicate charges.")
        .unwrap();
    core.add_chat_handover_draft_files(&id, std::slice::from_ref(&file))
        .unwrap();
    h.f.send("publish the branch").await;

    h.ends("codex", 1).await;
    let draft = core.chat_handover_draft(&id).unwrap();
    h.restart();
    settle(&h.f.host).await;

    assert_eq!(h.phase(&id), HandoverPhase::Review);
    assert_eq!(h.f.core().chat_handover_draft(&id).unwrap(), draft);
    assert_eq!(h.f.queued(), ["publish the branch"]);
    assert!(submissions(&h.claude).is_empty());

    let review = h.f.core().chat_handover_review(&id).unwrap();
    h.f.host
        .continue_handover(ContinueHandover {
            draft_revision: h.f.core().chat_handover(&id).unwrap().draft_revision,
            handover_id: id.clone(),
            request_id: "continue".into(),
            text: "Check duplicate charges.".into(),
            seen: review.parts,
            ..ContinueHandover::default()
        })
        .await
        .unwrap();
    settle(&h.f.host).await;
    h.works("claude-code", "Done.").await;
    h.restart();
    settle(&h.f.host).await;

    let sent = submissions(&h.claude);
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].text, "Check duplicate charges.");
    assert_eq!(sent[0].attachments, [file]);
    assert_eq!(submissions(&h.codex).len(), 1);
    // What was written for the source is kept, and the destination never gets it.
    assert_eq!(h.f.queued(), Vec::<String>::new());
    let held = h.f.core().chat_held_messages(&h.f.chat).unwrap();
    let held: Vec<_> = held.iter().map(|held| held.message.text.as_str()).collect();
    assert_eq!(held, ["publish the branch"]);
}
