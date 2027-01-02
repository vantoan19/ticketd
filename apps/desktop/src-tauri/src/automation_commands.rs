//! Commands for the Automations page. The rules live in the core; these translate.

use tauri::{AppHandle, State};
use tauri_plugin_autostart::ManagerExt;
use ticketd_core::{
    Automation, AutomationAgent, AutomationAgentSettings, AutomationDefinition, AutomationExample,
    AutomationRun, AutomationRunAgain, AutomationRunScope, AutomationRunSummary,
    AutomationStepStatus, DEFAULT_AUTOMATION_RUNS_AT_ONCE, Error, MOST_AUTOMATION_RUNS_AT_ONCE,
    StartStep, StepAutomation, StepStarted, StepState, Workspace,
};

use crate::automation_runner::AutomationRunner;
use crate::chat_commands::ChatBridge;
use crate::chats::StartTicketInput;

/// The workspace, once the start-up pass has ended the runs the previous process
/// left Running, so no page shows them as still going.
fn open_workspace() -> Result<ticketd_core::WorkspaceGuard, ticketd_core::Error> {
    crate::automation_runner::started();
    crate::open_workspace()
}

#[cfg_attr(test, derive(ts_rs::TS))]
/// An agent as the Agents list shows it: with the Automations that use it, which
/// is why it cannot be deleted while there are any.
#[derive(serde::Serialize)]
pub struct ListedAgent {
    #[serde(flatten)]
    agent: AutomationAgent,
    used_by: Vec<String>,
}

#[tauri::command]
pub fn automation_agent_list() -> Result<Vec<ListedAgent>, String> {
    open_workspace()
        .and_then(|workspace| {
            let mut usage = workspace.automation_agent_usage()?;
            Ok(workspace
                .automation_agents()?
                .into_iter()
                .map(|agent| ListedAgent {
                    used_by: usage.remove(&agent.id).unwrap_or_default(),
                    agent,
                })
                .collect())
        })
        .map_err(|error| error.to_string())
}

/// Read the draft defaults without creating an agent.
#[tauri::command]
pub fn automation_agent_defaults() -> AutomationAgentSettings {
    AutomationAgentSettings::default()
}

/// The Agents pane creates with defaults; the sheet submits its completed draft.
#[tauri::command]
pub fn automation_agent_create(
    settings: Option<AutomationAgentSettings>,
) -> Result<AutomationAgent, String> {
    open_workspace()
        .and_then(|mut workspace| match settings {
            Some(settings) => workspace.create_automation_agent(settings),
            None => workspace.create_new_automation_agent(),
        })
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn automation_agent_update(
    id: String,
    settings: AutomationAgentSettings,
) -> Result<AutomationAgent, String> {
    open_workspace()
        .and_then(|mut workspace| workspace.update_automation_agent(&id, settings))
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn automation_agent_connectors(
    broker: State<'_, std::sync::Arc<ticketd_connectors::reads::ReadBroker>>,
    id: String,
) -> Result<Vec<ticketd_connectors::reads::AutomationConnector>, crate::BridgeFailure> {
    broker.automation_connectors(&id).map_err(Into::into)
}

#[tauri::command]
pub fn automation_agent_choose_connector(
    broker: State<'_, std::sync::Arc<ticketd_connectors::reads::ReadBroker>>,
    id: String,
    connector: String,
    tool: Option<ticketd_core::connector_calls::ConnectorToolKey>,
    remove_tool: Option<String>,
    enabled: bool,
    here_only: Option<bool>,
) -> Result<Vec<ticketd_connectors::reads::AutomationConnector>, crate::BridgeFailure> {
    if let Some(remove_tool) = remove_tool {
        if enabled || here_only.unwrap_or_default() || tool.is_some() {
            return Err(crate::BridgeFailure::rejected(
                "The connector tool selection is invalid.",
            ));
        }
        return broker
            .remove_automation_connector_tool(&id, &connector, &remove_tool)
            .map_err(Into::into);
    }
    broker
        .choose_automation_connector(
            &id,
            &connector,
            tool,
            enabled,
            here_only.unwrap_or_default(),
        )
        .map_err(Into::into)
}

#[tauri::command]
pub fn automation_agent_delete(id: String) -> Result<(), String> {
    open_workspace()
        .and_then(|mut workspace| workspace.delete_automation_agent(&id))
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn automation_list() -> Result<Vec<Automation>, String> {
    open_workspace()
        .and_then(|workspace| workspace.automations())
        .map_err(|error| error.to_string())
}

/// A new Automation starts empty and off, and is edited in place.
#[tauri::command]
pub fn automation_create() -> Result<Automation, String> {
    open_workspace()
        .and_then(|mut workspace| workspace.create_automation(AutomationDefinition::default()))
        .map_err(|error| error.to_string())
}

/// One of the examples the empty page offers, as an Automation that is off.
#[tauri::command]
pub fn automation_create_example(example: AutomationExample) -> Result<Automation, String> {
    open_workspace()
        .and_then(|mut workspace| workspace.create_example_automation(example))
        .map_err(|error| error.to_string())
}

/// A copy of an Automation, off.
#[tauri::command]
pub fn automation_duplicate(id: String) -> Result<Automation, String> {
    open_workspace()
        .and_then(|mut workspace| workspace.duplicate_automation(&id))
        .map_err(|error| error.to_string())
}

/// Replaces the whole definition: renaming and reshaping are the same edit.
///
/// `typing` is an edit still being made, such as a field being typed in: it is
/// stored unless that would switch the Automation off, and the answer is the
/// Automation as it is stored either way.
#[tauri::command]
pub fn automation_update(
    id: String,
    definition: AutomationDefinition,
    typing: bool,
) -> Result<Automation, String> {
    open_workspace()
        .and_then(|mut workspace| {
            if typing {
                workspace.draft_automation(&id, definition)
            } else {
                workspace.update_automation(&id, definition)
            }
        })
        .map_err(|error| error.to_string())
}

/// Deletes an Automation. The runner ends its active runs and closes the agents
/// they had working.
#[tauri::command]
pub async fn automation_delete(
    runner: State<'_, AutomationRunner>,
    id: String,
) -> Result<(), String> {
    let runner = runner.get_for_command().await?;
    runner
        .delete_automation(&id)
        .await
        .map_err(|error| error.to_string())
}

/// On or off for this device only.
#[tauri::command]
pub fn automation_set_enabled(id: String, enabled: bool) -> Result<Automation, String> {
    open_workspace()
        .and_then(|mut workspace| workspace.set_automation_enabled(&id, enabled))
        .map_err(|error| error.to_string())
}

/// A step's text with its fields filled in from the ticket changed most recently,
/// and `tag` for the tag from the event. `None` while the Workspace has no ticket.
/// With `has_ticket` false it reads as a run without a ticket fills it in.
#[tauri::command]
pub fn automation_text_preview(
    text: String,
    tag: Option<String>,
    has_ticket: bool,
) -> Result<Option<String>, String> {
    open_workspace()
        .and_then(|workspace| workspace.preview_automation_text(&text, tag.as_deref(), has_ticket))
        .map_err(|error| error.to_string())
}

/// A run as a list shows it. The run view reads the whole run.
pub type ListedRun = AutomationRunSummary;

/// A page of the runs in `scope`. A list that passes no `limit` reads them all, as
/// before lists were paged; the 90-day retention bounds them.
fn run_page(
    scope: AutomationRunScope,
    limit: Option<u32>,
    offset: Option<u32>,
) -> Result<Vec<ListedRun>, String> {
    open_workspace()
        .and_then(|workspace| {
            workspace.automation_run_summaries(
                &scope,
                limit.unwrap_or(u32::MAX),
                offset.unwrap_or(0),
            )
        })
        .map_err(|error| error.to_string())
}

/// An Automation's runs on this device, newest first.
#[tauri::command]
pub fn automation_run_list(
    automation_id: String,
    limit: Option<u32>,
    offset: Option<u32>,
) -> Result<Vec<ListedRun>, String> {
    run_page(AutomationRunScope::Automation(automation_id), limit, offset)
}

/// The runs of the Agent at one Workflow step on this device, newest first.
#[tauri::command]
pub fn automation_run_list_for_step(
    step_id: String,
    limit: Option<u32>,
    offset: Option<u32>,
) -> Result<Vec<ListedRun>, String> {
    run_page(AutomationRunScope::Step(step_id), limit, offset)
}

/// The runs of every Automation on this device, optionally restricted to active runs.
#[tauri::command]
pub fn automation_run_list_all(
    limit: Option<u32>,
    offset: Option<u32>,
    active_only: Option<bool>,
) -> Result<Vec<ListedRun>, String> {
    let scope = if active_only.unwrap_or(false) {
        AutomationRunScope::Active
    } else {
        AutomationRunScope::All
    };
    run_page(scope, limit, offset)
}

/// The runs that acted on a ticket, newest first.
#[tauri::command]
pub fn automation_run_list_for_ticket(
    reference: String,
    limit: Option<u32>,
    offset: Option<u32>,
) -> Result<Vec<ListedRun>, String> {
    run_page(AutomationRunScope::Ticket(reference), limit, offset)
}

/// The run the person took over through this Chat, if they did.
#[tauri::command]
pub fn automation_run_taken_over_in(chat_id: String) -> Result<Option<ListedRun>, String> {
    open_workspace()
        .and_then(|workspace| workspace.automation_run_taken_over_in(&chat_id))
        .map(|run| run.map(ListedRun::from))
        .map_err(|error| error.to_string())
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(serde::Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum AgentChatSave {
    Waiting,
    Failed { detail: String },
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(serde::Serialize)]
pub struct RunDetails {
    #[serde(flatten)]
    run: AutomationRun,
    chat_save: Option<AgentChatSave>,
}

/// One run with its saved steps and the current agent Chat's save state.
#[tauri::command]
pub fn automation_run_get(bridge: State<'_, ChatBridge>, id: String) -> Result<RunDetails, String> {
    let run = open_workspace()
        .and_then(|workspace| workspace.automation_run(&id))
        .map_err(|error| error.to_string())?;
    let chat_save = run.steps.iter().find_map(|step| {
        let chat_id = step
            .chat_id
            .as_deref()
            .filter(|_| step.status == AutomationStepStatus::Running)?;
        let live = bridge.chats().live(chat_id);
        match live.problem {
            Some(ticketd_chat_host::ChatProblem::StorageFailed { detail }) => {
                Some(AgentChatSave::Failed { detail })
            }
            _ if live.saving => Some(AgentChatSave::Waiting),
            _ => None,
        }
    });
    Ok(RunDetails { run, chat_save })
}

/// Ends a run in progress as Needs attention. The runner closes the agent it had
/// working: the core no longer takes that turn's outcome, so nothing waits for it.
#[tauri::command]
pub async fn automation_run_stop(
    runner: State<'_, AutomationRunner>,
    id: String,
) -> Result<AutomationRun, String> {
    let runner = runner.get_for_command().await?;
    runner
        .stop_run(&id)
        .await
        .map_err(|error| error.to_string())
}

/// Queues a new run for the event that started a finished one, which then no
/// longer needs the person.
#[tauri::command]
pub fn automation_run_again(
    id: String,
    request_id: uuid::Uuid,
    reviewed: Option<Vec<ticketd_core::connector_calls::AutomationConnectorEffect>>,
    must_need_you: Option<bool>,
) -> Result<AutomationRunAgain, crate::BridgeFailure> {
    open_workspace()
        .and_then(|mut workspace| {
            let reviewed = reviewed.as_deref().unwrap_or(&[]);
            if must_need_you.unwrap_or(false) {
                workspace.run_automation_again_with_receipt_if_waiting(
                    &id,
                    reviewed,
                    Some(request_id),
                )
            } else {
                workspace.run_automation_again_with_receipt(&id, reviewed, Some(request_id))
            }
        })
        .map_err(Into::into)
}

/// "Run now": queues a run of an Automation that is run by hand. The runner starts
/// it at its next pass.
#[tauri::command]
pub fn automation_run_now(id: String) -> Result<AutomationRun, String> {
    open_workspace()
        .and_then(|mut workspace| workspace.run_automation_now(&id))
        .map_err(|error| error.to_string())
}

/// The person wants nothing more from a run that needs attention.
#[tauri::command]
pub fn automation_run_dismiss(id: String, undo: Option<bool>) -> Result<AutomationRun, String> {
    open_workspace()
        .and_then(|mut workspace| match undo {
            Some(undo) => workspace.set_run_attention_dismissed(&id, !undo),
            None => workspace.dismiss_automation_run(&id),
        })
        .map_err(|error| error.to_string())
}

/// "Stop it and turn off": off for this device, with the Automation's active runs
/// ended as Needs attention and their agents closed.
#[tauri::command]
pub async fn automation_stop_and_turn_off(
    runner: State<'_, AutomationRunner>,
    id: String,
) -> Result<Automation, String> {
    let runner = runner.get_for_command().await?;
    runner
        .stop_and_turn_off(&id)
        .await
        .map_err(|error| error.to_string())
}

#[cfg_attr(test, derive(ts_rs::TS))]
/// How many runs execute at once on this device, with what the setting starts at
/// and the most it takes.
#[derive(serde::Serialize)]
pub struct RunsAtOnce {
    runs: usize,
    default: usize,
    most: usize,
}

#[tauri::command]
pub fn automation_runs_at_once() -> Result<RunsAtOnce, String> {
    open_workspace()
        .and_then(|workspace| workspace.automation_runs_at_once())
        .map(|runs| RunsAtOnce {
            runs,
            default: DEFAULT_AUTOMATION_RUNS_AT_ONCE,
            most: MOST_AUTOMATION_RUNS_AT_ONCE,
        })
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn set_automation_runs_at_once(runs: usize) -> Result<(), String> {
    open_workspace()
        .and_then(|mut workspace| workspace.set_automation_runs_at_once(runs))
        .map_err(|error| error.to_string())
}

/// Whether the system starts ticketd when the person signs in to this computer.
#[tauri::command]
pub fn start_at_login(app: AppHandle) -> Result<bool, String> {
    app.autolaunch()
        .is_enabled()
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn set_start_at_login(app: AppHandle, enabled: bool) -> Result<(), String> {
    let autolaunch = app.autolaunch();
    // Asked only for a change: removing an entry that is not there is an error.
    if autolaunch.is_enabled().map_err(|error| error.to_string())? == enabled {
        return Ok(());
    }
    if enabled {
        autolaunch.enable()
    } else {
        autolaunch.disable()
    }
    .map_err(|error| error.to_string())
}

/// What goes on at the step of each of these tickets, on this computer.
#[tauri::command]
pub fn step_states(
    bridge: State<'_, ChatBridge>,
    references: Vec<String>,
) -> Result<Vec<StepState>, String> {
    let chats = bridge.chats();
    open_workspace()
        .and_then(|workspace| {
            workspace.step_states_with(&references, &|app| chats.agent_app_ready(app))
        })
        .map_err(|error| error.to_string())
}

/// The steps set to start their Agent by itself, for Settings → Automations.
#[tauri::command]
pub fn step_automations() -> Result<Vec<StepAutomation>, String> {
    open_workspace()
        .and_then(|workspace| workspace.step_automations())
        .map_err(|error| error.to_string())
}

/// On or off on this computer, for the Agent and access each step has now.
#[tauri::command]
pub fn switch_steps(steps: Vec<String>, on: bool) -> Result<(), String> {
    open_workspace()
        .and_then(|mut workspace| workspace.switch_steps(&steps, on))
        .map_err(|error| error.to_string())
}

/// The person's Start of the Agent at a ticket's step. An Agent that works alone
/// starts after five seconds. For one that cannot, this opens the Chat the person
/// drives, so the page never has to know the difference.
#[tauri::command]
pub async fn start_step(
    bridge: State<'_, ChatBridge>,
    request_id: String,
    start: StartStep,
) -> Result<StepStarted, String> {
    start_or_open(bridge, start, move |workspace, start| {
        workspace.start_step(&request_id, start)
    })
    .await
}

/// The person's "Check again": the ticket goes back to its check, which starts.
#[tauri::command]
pub async fn check_again(
    bridge: State<'_, ChatBridge>,
    request_id: String,
    start: StartStep,
) -> Result<StepStarted, String> {
    start_or_open(bridge, start, move |workspace, start| {
        workspace.check_again(&request_id, start)
    })
    .await
}

async fn start_or_open(
    bridge: State<'_, ChatBridge>,
    start: StartStep,
    write: impl FnOnce(&mut Workspace, &StartStep) -> Result<StepStarted, Error> + Send + 'static,
) -> Result<StepStarted, String> {
    let reference = start.reference.clone();
    let started = crate::command_dispatch::blocking(move || {
        open_workspace().and_then(|mut workspace| write(&mut workspace, &start))
    })
    .await
    .map_err(|error| error.to_string())?
    .map_err(|error| error.to_string())?;
    let StepStarted::YoursToDrive { agent, .. } = started else {
        return Ok(started);
    };
    let created = bridge
        .chats()
        .start_driven_step(StartTicketInput {
            reference,
            agent_id: agent.clone(),
        })
        .await
        .map_err(|failure| failure.message)?;
    match created.send_error {
        Some(error) => Err(error),
        None => Ok(StepStarted::YoursToDrive {
            agent,
            chat_id: Some(created.chat_id),
        }),
    }
}

command_family![
    automation_agent_list: blocking,
    automation_agent_defaults,
    automation_agent_create: blocking,
    automation_agent_update: blocking,
    automation_agent_delete: blocking,
    automation_agent_connectors: blocking,
    automation_agent_choose_connector: blocking,
    automation_list: blocking,
    automation_create: blocking,
    automation_create_example: blocking,
    automation_duplicate: blocking,
    automation_update: blocking,
    automation_delete,
    automation_set_enabled: blocking,
    automation_run_list: blocking,
    automation_run_list_all: blocking,
    automation_text_preview: blocking,
    automation_run_get: blocking,
    automation_run_stop,
    automation_run_again: blocking,
    automation_run_now: blocking,
    automation_run_dismiss: blocking,
    automation_run_taken_over_in: blocking,
    automation_run_list_for_step: blocking,
    automation_run_list_for_ticket: blocking,
    step_states: blocking,
    step_automations: blocking,
    switch_steps: blocking,
    start_step,
    check_again,
    automation_stop_and_turn_off,
    automation_runs_at_once: blocking,
    set_automation_runs_at_once: blocking,
    start_at_login: blocking,
    set_start_at_login: blocking,
];
