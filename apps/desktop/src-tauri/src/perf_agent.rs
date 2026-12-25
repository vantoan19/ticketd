//! Opt-in speed-scene scripted agent (`perf-lab` feature only).
//!
//! When `TICKETD_PERF_AGENT` is set, Chats run on scripted fake adapters and the
//! measurement harness can invoke `perf_agent` to emit deterministic tool steps.
use std::{
    sync::{Arc, OnceLock},
    time::{Duration, Instant},
};

use serde_json::{Value, json};
use ticketd_chat_host::{
    EventKind, HarnessAdapter, NativeItemId, NativeTurnId, ProviderDetail, ToolStatus, TurnOutcome,
};
use ticketd_test_support::chat::FakeAdapter;

static AGENT: OnceLock<FakeAdapter> = OnceLock::new();

pub(crate) fn adapters() -> Option<Vec<Arc<dyn HarnessAdapter>>> {
    std::env::var_os("TICKETD_PERF_AGENT")?;
    let codex = AGENT.get_or_init(FakeAdapter::codex).clone();
    Some(vec![Arc::new(codex), Arc::new(FakeAdapter::claude())])
}

pub(crate) async fn work(
    turn: u64,
    steps: u32,
    gap_ms: u64,
    input: usize,
    output: usize,
    end: bool,
) -> Result<Value, String> {
    let agent = AGENT.get().ok_or("no scripted agent")?;
    let native = NativeTurnId::new(format!("turn-{turn}"));
    let begun = Instant::now();
    let run = uuid::Uuid::new_v4().simple().to_string();
    let mut slowest: u128 = 0;
    let gap = Duration::from_millis(gap_ms);
    for step in 0..steps {
        let id = format!("perf-{turn}-{run}-{step}");
        let command = format!(
            "git status --short; echo {step} {}",
            "synthetic payload ".repeat(input / 18)
        );
        let detail = json!({"type": "commandExecution", "id": id, "command": command, "cwd": "."});
        let tool = |status, output: Option<String>| EventKind::ToolUpdated {
            turn: native.clone(),
            item: NativeItemId::new(id.clone()),
            title: command.clone(),
            status,
            output,
            detail: Some(ProviderDetail::new("commandExecution", &detail.to_string())),
        };
        let at = Instant::now();
        if !agent.emit(tool(ToolStatus::Running, None)).await {
            return Err(format!("no live session at step {step}"));
        }
        tokio::time::sleep(gap / 2).await;
        agent
            .emit(tool(
                ToolStatus::Succeeded,
                Some("result line\n".repeat(output / 12)),
            ))
            .await;
        agent
            .emit(EventKind::TextDelta {
                turn: native.clone(),
                item: NativeItemId::new(format!("perf-text-{turn}-{run}")),
                text: format!("Finished step {step}. "),
            })
            .await;
        slowest = slowest.max(
            at.elapsed()
                .as_millis()
                .saturating_sub(u128::from(gap_ms) / 2),
        );
        tokio::time::sleep(gap / 2).await;
    }
    if end {
        agent
            .emit(EventKind::TurnEnded {
                turn: native,
                outcome: TurnOutcome::Completed,
                submissions: Vec::new(),
            })
            .await;
    }
    let slowest_ms = u64::try_from(slowest).unwrap_or(u64::MAX);
    Ok(json!({
        "steps": steps,
        "seconds": begun.elapsed().as_secs_f64(),
        "slowest_emit_ms": slowest_ms,
    }))
}

#[tauri::command]
pub(crate) async fn perf_agent(
    turn: u64,
    steps: u32,
    gap_ms: u64,
    input: usize,
    output: usize,
    end: bool,
) -> Result<Value, String> {
    work(turn, steps, gap_ms, input, output, end).await
}
