use ticketd_chat_host::{HarnessAdapter, Inspection, LoginState};
use ticketd_core::{
    BeginHandover, HandoverPhase, HandoverTiming, HandoverTo, HandoverWait, SendHandover,
};

use super::super::{sent_with, settle};
use super::{Three, agents, submissions};
use crate::settle::sign_out;

fn opening(h: &Three, to: HandoverTo, timing: HandoverTiming) -> SendHandover {
    sent_with(
        BeginHandover {
            cancel_restart: None,
            request_id: "review-handoff-account".into(),
            chat_id: h.f.chat.clone(),
            to,
            timing,
        },
        "Review the change.",
    )
}

#[tokio::test(start_paused = true)]
async fn agent_only_handoff_to_codex_uses_its_approved_login() {
    for next in [Some("subscription-a"), Some("subscription-b"), None] {
        let h = Three::new("claude-code");
        h.codex.set_usage_identity(Some("subscription-a"));
        let reviewer = h.agent("Reviewer", "codex", "REVIEWER");
        h.f.send("Finish the current task.").await;
        let running = h.takes("claude-code").await;
        let request = opening(&h, agents::to(&reviewer, None), HandoverTiming::AfterTurn);
        let row = h.f.host.send_handover(request.clone()).await.unwrap();
        assert_eq!(row.phase, HandoverPhase::Waiting);
        assert_eq!(row.to.harness, "codex");

        h.codex.set_usage_identity(next);
        if next.is_none() {
            sign_out(&h.codex).await;
        }
        assert_eq!(h.f.host.send_handover(request).await.unwrap().id, row.id);
        h.ends("claude-code", running).await;
        h.f.host.check_handover(&h.f.chat).await.unwrap();
        settle(&h.f.host).await;

        match next {
            Some("subscription-a") => {
                assert_eq!(h.phase(&row.id), HandoverPhase::Accepted);
                assert_eq!(submissions(&h.codex).len(), 1);
                assert_eq!(submissions(&h.codex)[0].text, "Review the change.");
            }
            changed => {
                assert!(submissions(&h.codex).is_empty());
                assert_eq!(h.harness(), "claude-code");
                let held = h.f.core().chat_handover(&row.id).unwrap();
                assert_eq!(
                    held.waits,
                    Some(if changed.is_none() {
                        HandoverWait::SignIn
                    } else {
                        HandoverWait::Changed
                    })
                );
            }
        }
    }
}

#[tokio::test(start_paused = true)]
async fn agent_only_handoff_away_from_codex_needs_no_source_login_probe() {
    let h = Three::new("codex");
    let reviewer = h.agent("Reviewer", "claude-code", "REVIEWER");
    sign_out(&h.codex).await;
    let row =
        h.f.host
            .send_handover(opening(
                &h,
                agents::to(&reviewer, None),
                HandoverTiming::Now,
            ))
            .await
            .unwrap();
    h.f.host.check_handover(&h.f.chat).await.unwrap();
    settle(&h.f.host).await;

    assert_eq!(h.codex.handover_account_probes(), 0);
    assert_eq!(row.to.harness, "claude-code");
    assert_eq!(submissions(&h.claude).len(), 1);
    assert_eq!(submissions(&h.claude)[0].text, "Review the change.");
}

fn codex_switch(h: &Three) -> SendHandover {
    opening(
        h,
        HandoverTo {
            harness: Some("codex".into()),
            ..HandoverTo::default()
        },
        HandoverTiming::Now,
    )
}

pub(super) async fn start_reviewed(h: &Three, id: &str) {
    let shown = h.f.core().chat_handover(id).unwrap();
    h.f.host
        .start_handover_with_access(id, shown.wait_revision, Default::default())
        .await
        .unwrap();
}

#[tokio::test(start_paused = true)]
async fn system_codex_subscription_without_a_personal_identity_waits_for_confirmation() {
    let h = Three::new("claude-code");
    // Codex reports SignedIn with no handoff identity when only the workspace is known.
    h.codex.set_usage_identity(None);
    let row = h.f.host.send_handover(codex_switch(&h)).await.unwrap();
    h.f.host.check_handover(&h.f.chat).await.unwrap();
    settle(&h.f.host).await;

    for _ in 0..2 {
        assert!(h.codex.opens().is_empty());
        assert_eq!(
            h.f.core().chat_handover(&row.id).unwrap().waits,
            Some(HandoverWait::Changed)
        );
        start_reviewed(&h, &row.id).await;
        h.f.host.check_handover(&h.f.chat).await.unwrap();
        settle(&h.f.host).await;
    }

    h.codex.set_usage_identity(Some("subscription-a"));
    h.f.host.check_handover(&h.f.chat).await.unwrap();
    assert!(submissions(&h.codex).is_empty());
    start_reviewed(&h, &row.id).await;
    assert!(submissions(&h.codex).is_empty());
    start_reviewed(&h, &row.id).await;
    h.f.host.check_handover(&h.f.chat).await.unwrap();
    settle(&h.f.host).await;
    assert_eq!(h.phase(&row.id), HandoverPhase::Accepted);
    assert_eq!(submissions(&h.codex).len(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_second_login_change_requires_its_own_start_notice() {
    let h = Three::new("claude-code");
    h.codex.set_usage_identity(Some("subscription-a"));
    h.f.send("Finish the current task.").await;
    let running = h.takes("claude-code").await;
    let mut request = codex_switch(&h);
    request.begin.timing = HandoverTiming::AfterTurn;
    let id = h.f.host.send_handover(request).await.unwrap().id;

    h.codex.set_usage_identity(Some("subscription-b"));
    h.ends("claude-code", running).await;
    h.f.host.check_handover(&h.f.chat).await.unwrap();
    settle(&h.f.host).await;
    let shown = h.f.core().chat_handover(&id).unwrap();
    assert_eq!(shown.waits, Some(HandoverWait::Changed));

    h.codex.set_usage_identity(Some("subscription-c"));
    for _ in 0..2 {
        h.f.host
            .start_handover_with_access(&id, shown.wait_revision.clone(), Default::default())
            .await
            .unwrap();
        h.f.host.check_handover(&h.f.chat).await.unwrap();
        settle(&h.f.host).await;
        assert!(submissions(&h.codex).is_empty());
        let still_waiting = h.f.core().chat_handover(&id).unwrap();
        assert_eq!(still_waiting.waits, Some(HandoverWait::Changed));
        assert_ne!(still_waiting.wait_revision, shown.wait_revision);
    }

    start_reviewed(&h, &id).await;
    h.f.host.check_handover(&h.f.chat).await.unwrap();
    settle(&h.f.host).await;
    assert_eq!(submissions(&h.codex).len(), 1);
}

#[tokio::test(start_paused = true)]
async fn system_codex_non_subscription_login_needs_no_subscription_identity() {
    let h = Three::new("claude-code");
    h.codex.set_usage_identity(None);
    let mut inspection = h.codex.inspect().await;
    if let Inspection::Installed { ref mut login, .. } = inspection {
        *login = LoginState::NonSubscription;
    }
    h.codex.set_inspection(inspection);
    let row = h.f.host.send_handover(codex_switch(&h)).await.unwrap();
    h.f.host.check_handover(&h.f.chat).await.unwrap();
    settle(&h.f.host).await;

    assert_eq!(h.phase(&row.id), HandoverPhase::Accepted);
    assert_eq!(submissions(&h.codex).len(), 1);
}

#[tokio::test(start_paused = true)]
async fn returning_to_system_codex_under_another_login_starts_a_fresh_guest() {
    use ticketd_chat_host::{SendMode, SessionStart};

    let h = Three::new("codex");
    h.codex.set_usage_identity(Some("subscription-a"));
    let guest = h.agent("Reviewer", "codex", "REVIEWER");
    let invite = |request: &str| {
        h.f.core()
            .address_chat_agent(request, &h.f.chat, &guest)
            .unwrap();
    };
    invite("first-guest");
    h.f.host
        .send(
            &h.f.chat,
            Some("first-guest"),
            "Check the change.",
            SendMode::Auto,
        )
        .await
        .unwrap();
    settle(&h.f.host).await;
    let turn = h.takes("codex").await;
    h.ends("codex", turn).await;
    h.says("codex", "Thanks.").await;

    let out = h.begin("leave-codex", "claude-code").await;
    h.go_on(&out, "continue").await;
    h.works("claude-code", "Done.").await;

    h.codex.set_usage_identity(Some("subscription-b"));
    let back = h.f.host.send_handover(codex_switch(&h)).await.unwrap();
    h.f.host.check_handover(&h.f.chat).await.unwrap();
    settle(&h.f.host).await;
    let turn = h.takes("codex").await;
    h.ends("codex", turn).await;
    assert_eq!(h.phase(&back.id), HandoverPhase::Accepted);

    invite("returning-guest");
    h.f.host
        .send(
            &h.f.chat,
            Some("returning-guest"),
            "Check the follow-up.",
            SendMode::Auto,
        )
        .await
        .unwrap();
    settle(&h.f.host).await;
    assert_eq!(
        submissions(&h.codex).last().unwrap().text,
        "Check the follow-up."
    );
    assert_eq!(h.codex.opens().last().unwrap().session, SessionStart::New);
}

#[tokio::test(start_paused = true)]
async fn fresh_plain_claude_handoff_works_when_personal_identity_is_unavailable() {
    let h = Three::new("codex");
    h.claude.set_usage_identity(None);
    let row =
        h.f.host
            .send_handover(opening(
                &h,
                HandoverTo {
                    harness: Some("claude-code".into()),
                    ..HandoverTo::default()
                },
                HandoverTiming::Now,
            ))
            .await
            .unwrap();
    h.f.host.check_handover(&h.f.chat).await.unwrap();
    settle(&h.f.host).await;
    assert_eq!(submissions(&h.claude).len(), 1);
    h.takes("claude-code").await;
    assert_eq!(h.phase(&row.id), HandoverPhase::Accepted);
    assert_eq!(
        h.claude.opens()[0].settings.permission.as_deref(),
        Some("default")
    );
}

#[tokio::test(start_paused = true)]
async fn an_older_saved_handoff_without_account_approval_needs_editing() {
    let mut h = Three::new("claude-code");
    let request = codex_switch(&h);
    // An older Workspace can have an approved message before approvals
    // recorded any proof of the account. Do not retrofit a grant from Start.
    let row = h.f.core().send_chat_handover(&request).unwrap();
    h.f.host.quit().await;
    h.codex.set_usage_identity(Some("different-account"));
    h.restart();
    let waiting = h.f.host.start_handover(&row.id).await.unwrap();
    h.f.host.check_handover(&h.f.chat).await.unwrap();
    settle(&h.f.host).await;
    assert_eq!(waiting.waits, Some(HandoverWait::AccountReview));
    assert_eq!(waiting.draft, request.text);
    assert!(h.codex.opens().is_empty());
    assert!(submissions(&h.codex).is_empty());
}

#[tokio::test(start_paused = true)]
async fn waiting_handoff_to_claude_holds_for_a_changed_or_missing_identity() {
    for next in [Some("claude-a"), Some("claude-b"), None] {
        let h = Three::new("codex");
        h.claude.set_usage_identity(Some("claude-a"));
        h.f.send("Finish the current task.").await;
        let running = h.takes("codex").await;
        let request = opening(
            &h,
            HandoverTo {
                harness: Some("claude-code".into()),
                ..HandoverTo::default()
            },
            HandoverTiming::AfterTurn,
        );
        let row = h.f.host.send_handover(request.clone()).await.unwrap();
        assert_eq!(row.phase, HandoverPhase::Waiting);
        h.claude.set_usage_identity(next);
        assert_eq!(h.f.host.send_handover(request).await.unwrap().id, row.id);
        h.ends("codex", running).await;
        h.f.host.check_handover(&h.f.chat).await.unwrap();
        settle(&h.f.host).await;

        if next == Some("claude-a") {
            assert_eq!(submissions(&h.claude).len(), 1);
            continue;
        }
        assert!(submissions(&h.claude).is_empty());
        assert_eq!(
            h.f.core().chat_handover(&row.id).unwrap().waits,
            Some(HandoverWait::Changed)
        );
        if next.is_none() {
            start_reviewed(&h, &row.id).await;
            h.f.host.check_handover(&h.f.chat).await.unwrap();
            settle(&h.f.host).await;
            assert!(submissions(&h.claude).is_empty());
            assert_eq!(
                h.f.core().chat_handover(&row.id).unwrap().waits,
                Some(HandoverWait::Changed)
            );
        }

        h.claude.set_usage_identity(Some("claude-b"));
        start_reviewed(&h, &row.id).await;
        if next.is_none() {
            assert!(submissions(&h.claude).is_empty());
            start_reviewed(&h, &row.id).await;
        }
        h.f.host.check_handover(&h.f.chat).await.unwrap();
        settle(&h.f.host).await;
        assert_eq!(submissions(&h.claude).len(), 1);
    }
}

#[tokio::test(start_paused = true)]
async fn send_holds_the_draft_when_the_previewed_login_changes() {
    use ticketd_chat_host::HandoverAccountReview;

    for current in [Some("subscription-a"), Some("subscription-b"), None] {
        let h = Three::new("claude-code");
        // The desktop sends back the identity from the same observation as its account label.
        let reviewed = HandoverAccountReview {
            harness: "codex".into(),
            identity: "subscription-a".into(),
        };
        h.codex.set_usage_identity(current);
        let sent =
            h.f.host
                .send_handover_with_account_review(codex_switch(&h), Some(reviewed))
                .await;
        h.f.host.check_handover(&h.f.chat).await.unwrap();
        settle(&h.f.host).await;

        if current == Some("subscription-a") {
            assert_eq!(h.phase(&sent.unwrap().id), HandoverPhase::Accepted);
            assert_eq!(submissions(&h.codex).len(), 1);
        } else {
            assert!(matches!(
                sent,
                Err(ticketd_chat_host::HostError::HandoverAccountChanged)
            ));
            assert!(h.codex.opens().is_empty());
            assert!(h.f.core().open_chat_handover(&h.f.chat).unwrap().is_none());
            if let Some(identity) = current {
                let reviewed = HandoverAccountReview {
                    harness: "codex".into(),
                    identity: identity.into(),
                };
                let sent =
                    h.f.host
                        .send_handover_with_account_review(codex_switch(&h), Some(reviewed))
                        .await
                        .unwrap();
                h.f.host.check_handover(&h.f.chat).await.unwrap();
                settle(&h.f.host).await;
                assert_eq!(h.phase(&sent.id), HandoverPhase::Accepted);
                assert_eq!(submissions(&h.codex).len(), 1);
            }
        }
    }
}

#[tokio::test(start_paused = true)]
async fn restarting_a_full_access_handoff_requires_the_approved_login() {
    for (from, to, full_access) in [
        ("claude-code", "codex", "full-access"),
        ("codex", "claude-code", "bypassPermissions"),
    ] {
        for (restart, approved, current) in [
            (true, Some("account-a"), Some("account-a")),
            (true, Some("account-a"), Some("account-b")),
            (true, Some("account-a"), None),
            (true, None, Some("account-b")),
            (false, Some("account-a"), Some("account-b")),
        ] {
            let mut h = Three::new(from);
            h.fake(to).set_usage_identity(approved);
            h.f.send("Finish the current task.").await;
            let running = h.takes(from).await;
            let request = opening(
                &h,
                HandoverTo {
                    harness: Some(to.into()),
                    permission: Some(full_access.into()),
                    ..HandoverTo::default()
                },
                HandoverTiming::AfterTurn,
            );
            let row = h.f.host.send_handover(request).await.unwrap();
            assert_eq!(row.phase, HandoverPhase::Waiting);
            assert_eq!(row.to.permission.as_deref(), Some(full_access));

            if restart {
                h.f.host.quit().await;
                h.fake(to).set_usage_identity(current);
                h.restart();
                h.f.host.check_handover(&h.f.chat).await.unwrap();
                assert_eq!(
                    h.f.core().chat_handover(&row.id).unwrap().waits,
                    Some(HandoverWait::Reopened)
                );
            } else {
                h.fake(to).set_usage_identity(current);
                h.ends(from, running).await;
            }
            assert!(h.fake(to).opens().is_empty());

            // Another Start on an account-related wait must not carry over Full access.
            for _ in 0..2 {
                let started = h.f.host.start_handover(&row.id).await.unwrap();
                h.f.host.check_handover(&h.f.chat).await.unwrap();
                settle(&h.f.host).await;

                if current == Some("account-a") {
                    assert_eq!(submissions(h.fake(to)).len(), 1, "{to}");
                    h.takes(to).await;
                    assert_eq!(h.phase(&row.id), HandoverPhase::Accepted, "{to}");
                    let opens = h.fake(to).opens();
                    assert_eq!(opens.len(), 1, "{to}");
                    assert_eq!(opens[0].settings.permission.as_deref(), Some(full_access));
                    assert_eq!(submissions(h.fake(to))[0].text, "Review the change.");
                    break;
                }

                assert!(
                    h.fake(to).opens().is_empty(),
                    "{to}, {restart}, {current:?}"
                );
                assert!(submissions(h.fake(to)).is_empty(), "{to}");
                let held = h.f.core().chat_handover(&row.id).unwrap();
                assert_eq!(held.waits, Some(HandoverWait::AccountReview), "{to}");
                assert_eq!(started.waits, held.waits);
                assert!(
                    held.refusal
                        .as_deref()
                        .unwrap()
                        .contains("Edit the message")
                );
                assert_eq!(held.draft, "Review the change.");
            }
            if current != Some("account-a") {
                let draft = h.f.host.take_back_handover(&row.id).await.unwrap();
                assert_eq!(draft.text, "Review the change.");
                assert_eq!(draft.to.harness.as_deref(), Some(to));
                assert_eq!(draft.to.permission, None);
            }
        }
    }
}

#[tokio::test(start_paused = true)]
async fn sign_in_start_cannot_rebind_full_access_after_the_first_probe() {
    use ticketd_chat_host::{Problem, ProblemKind};

    let h = Three::new("claude-code");
    h.codex.set_usage_identity(Some("approved-account"));
    h.codex.fail_next_open(Problem {
        kind: ProblemKind::LoginRequired,
        message: "Sign in again.".to_owned(),
        detail: None,
        resets_at: None,
    });
    let mut request = codex_switch(&h);
    request.begin.to.permission = Some("full-access".into());
    let row = h.f.host.send_handover(request).await.unwrap();
    h.codex.wait_for_open_attempts(1).await;
    settle(&h.f.host).await;
    h.f.host.check_handover(&h.f.chat).await.unwrap();
    let shown = h.f.core().chat_handover(&row.id).unwrap();
    assert_eq!(shown.waits, Some(HandoverWait::SignIn));

    // The first Start probe still sees the original login. Everything after it
    // sees a different one, including the probe before opening the destination.
    h.codex
        .change_identity_after_handover_probe("different-account");
    h.f.host
        .start_handover_with_access(&row.id, shown.wait_revision, Default::default())
        .await
        .unwrap();
    h.f.host.check_handover(&h.f.chat).await.unwrap();
    settle(&h.f.host).await;

    assert!(h.codex.opens().is_empty());
    assert!(submissions(&h.codex).is_empty());
    let held = h.f.core().chat_handover(&row.id).unwrap();
    assert_eq!(held.waits, Some(HandoverWait::AccountReview));
    assert_eq!(held.draft, "Review the change.");
}

#[tokio::test(start_paused = true)]
async fn handoff_login_proof_stays_out_of_the_backup() {
    let h = Three::new("claude-code");
    let identity = "synthetic-system-codex-signed-in-person";
    h.codex.set_usage_identity(Some(identity));
    h.f.send("Finish the current task.").await;
    h.takes("claude-code").await;
    let row =
        h.f.host
            .send_handover(opening(
                &h,
                HandoverTo {
                    harness: Some("codex".into()),
                    ..HandoverTo::default()
                },
                HandoverTiming::AfterTurn,
            ))
            .await
            .unwrap();
    assert_eq!(row.phase, HandoverPhase::Waiting);
    let mut workspace = h.f.core();
    let binding = workspace
        .chat_handover_account_binding(&row.id)
        .unwrap()
        .unwrap();
    let proof = binding.proof.as_bytes();
    let local_file_has_raw_identity = |bytes: &[u8]| {
        bytes
            .windows(identity.len())
            .any(|window| window == identity.as_bytes())
    };
    assert!(!local_file_has_raw_identity(
        &std::fs::read(&h.f.path).unwrap()
    ));
    let local_wal = h.f.path.with_file_name(format!(
        "{}-wal",
        h.f.path.file_name().unwrap().to_string_lossy()
    ));
    if let Ok(bytes) = std::fs::read(local_wal) {
        assert!(!local_file_has_raw_identity(&bytes));
    }

    let backup = h.f._dir.path().join("backup.sqlite3");
    workspace.backup(&backup).unwrap();
    let exported = std::fs::read(backup).unwrap();
    assert!(!exported.windows(proof.len()).any(|window| window == proof));
    assert!(!local_file_has_raw_identity(&exported));
}
